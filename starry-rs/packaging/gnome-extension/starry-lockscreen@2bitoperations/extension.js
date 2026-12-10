// Starry Night Lock Screen — GNOME Shell 48 extension.
//
// While the session is locked, shows the live Starry Night sky behind
// GNOME's own lock screen (in place of the blurred wallpaper). GNOME's
// clock, notifications and password prompt stay on top and keep doing the
// authentication; this extension only adds pixels underneath them.
//
// How: for each monitor we spawn `starry-lock-feed <w> <h> <fps>`, which
// renders offscreen with wgpu into a shared tmpfs file and tells us over
// its stdout when a frame is ready (protocol: see
// starry-app/src/bin/starry-lock-feed.rs). We memory-map that file once and
// hand the mapping straight to an St.ImageContent each frame — no copies in
// JS — then ack so the feed can draw the next one. The actors sit directly
// above the UnlockDialog's `_backgroundGroup` (private API; checked against
// 48.0).
//
// Failure is boring on purpose: if the feed is missing or dies, its actor
// is removed and the stock blurred wallpaper shows through. Feeds stop on
// unlock, while the lock screen is faded to black, and while the monitors
// are powered down.

import Clutter from 'gi://Clutter';
import Cogl from 'gi://Cogl';
import Gio from 'gi://Gio';
import GLib from 'gi://GLib';
import Meta from 'gi://Meta';
import St from 'gi://St';

import * as Main from 'resource:///org/gnome/shell/ui/main.js';
import {Extension} from 'resource:///org/gnome/shell/extensions/extension.js';

const FPS = 30;
const FEED_NAME = 'starry-lock-feed';
// The UnlockDialog is created slightly before or after `locked-changed`
// depending on how the lock was triggered; poll briefly for it.
const DIALOG_POLL_MS = 200;
const DIALOG_POLL_TRIES = 25;
const ACK = new GLib.Bytes(new TextEncoder().encode('\n'));

/** One monitor's sky: a feed subprocess plus the actor showing its frames. */
class MonitorSky {
    constructor(feedPath, monitor, onGone) {
        this._onGone = onGone;
        this._cancellable = new Gio.Cancellable();

        this.actor = new St.Widget({
            x: monitor.x,
            y: monitor.y,
            width: monitor.width,
            height: monitor.height,
            visible: false, // until the first frame arrives
        });
        // Stars are 1-2 px points; keep them crisp if Clutter rescales.
        this.actor.set_content_scaling_filters(
            Clutter.ScalingFilter.NEAREST, Clutter.ScalingFilter.NEAREST);
        this.actor.connect('destroy', () => this._cleanup());

        this._proc = Gio.Subprocess.new(
            [feedPath, `${monitor.width}`, `${monitor.height}`, `${FPS}`],
            Gio.SubprocessFlags.STDIN_PIPE | Gio.SubprocessFlags.STDOUT_PIPE |
            Gio.SubprocessFlags.STDERR_SILENCE);
        this._acks = this._proc.get_stdin_pipe();
        this._lines = new Gio.DataInputStream({
            base_stream: this._proc.get_stdout_pipe(),
            close_base_stream: true,
        });
        this._readLine(line => this._onHeader(line));
    }

    _readLine(handler) {
        this._lines.read_line_async(GLib.PRIORITY_DEFAULT, this._cancellable, (s, res) => {
            try {
                const [line] = s.read_line_finish_utf8(res);
                if (line === null)
                    throw new Error('feed exited');
                handler(line);
            } catch (e) {
                this._fail(e);
            }
        });
    }

    _onHeader(line) {
        const m = /^STARRY2 (\d+) (\d+) (\d+) (.+)$/.exec(line);
        if (!m)
            throw new Error(`unexpected feed header: ${line}`);
        [this._width, this._height, this._stride] = m.slice(1, 4).map(Number);
        this._mapped = GLib.MappedFile.new(m[4], false);
        if (this._mapped.get_length() < this._stride * this._height)
            throw new Error('frame file too small');
        // A live view of the shared file: each frame's pixels appear here.
        this._pixels = this._mapped.get_bytes();
        this._content = St.ImageContent.new_with_preferred_size(this._width, this._height);
        this.actor.content = this._content;
        this._readLine(l => this._onFrame(l));
    }

    _onFrame(line) {
        if (line !== 'F')
            throw new Error(`unexpected feed message: ${line}`);
        const coglContext = global.stage.context.get_backend().get_cogl_context();
        // Opaque frames, so declaring them premultiplied is exact and saves
        // Cogl a per-pixel premultiply pass on every upload.
        this._content.set_bytes(coglContext, this._pixels,
            Cogl.PixelFormat.RGBA_8888_PRE, this._width, this._height, this._stride);
        this.actor.show();
        // Uploaded (set_bytes copies to the GPU), so the feed may reuse the file.
        this._acks.write_bytes_async(ACK, GLib.PRIORITY_DEFAULT, this._cancellable, (s, res) => {
            try {
                s.write_bytes_finish(res);
            } catch (e) {
                this._fail(e);
            }
        });
        this._readLine(l => this._onFrame(l));
    }

    _fail(e) {
        if (this._cancellable.is_cancelled())
            return; // our own shutdown, not an error
        console.warn(`starry-lockscreen: ${e.message}`);
        this.destroy();
    }

    destroy() {
        if (!this._gone)
            this.actor.destroy(); // -> _cleanup()
    }

    _cleanup() {
        if (this._gone)
            return;
        this._gone = true;
        this._cancellable.cancel();
        this._proc.force_exit();
        this._pixels = null;
        this._mapped = null;
        this._onGone(this);
    }
}

export default class StarryLockscreenExtension extends Extension {
    enable() {
        this._skies = [];
        this._group = null;
        this._pollId = 0;
        this._pollTries = 0;
        this._feedPath = this._findFeed();
        if (!this._feedPath)
            console.warn(`starry-lockscreen: ${FEED_NAME} not found; doing nothing`);

        const shield = Main.screenShield;
        shield?.connectObject('locked-changed', () => this._sync(), this);
        // Locking fades to black ("lightbox") until the user wakes the
        // screen; idle locking does the same before the panel powers down.
        for (const lightbox of this._lightboxes())
            lightbox.connectObject('notify::active', () => this._sync(), this);
        global.backend.get_monitor_manager().connectObject(
            'power-save-mode-changed', () => this._sync(), this);
        Main.layoutManager.connectObject('monitors-changed', () => {
            this._stop();
            this._sync();
        }, this);
        this._sync();
    }

    disable() {
        Main.screenShield?.disconnectObject(this);
        for (const lightbox of this._lightboxes())
            lightbox.disconnectObject(this);
        global.backend.get_monitor_manager().disconnectObject(this);
        Main.layoutManager.disconnectObject(this);
        this._stop();
    }

    /** Bundled binary (per-user install) first, then $PATH (the .deb). */
    _findFeed() {
        const bundled = GLib.build_filenamev([this.path, FEED_NAME]);
        if (GLib.file_test(bundled, GLib.FileTest.IS_EXECUTABLE))
            return bundled;
        return GLib.find_program_in_path(FEED_NAME);
    }

    /** ScreenShield's fade-to-black overlays (private API; 48.0). */
    _lightboxes() {
        const shield = Main.screenShield;
        return [shield?._shortLightbox, shield?._longLightbox].filter(Boolean);
    }

    _shouldRun() {
        if (!this._feedPath || !Main.screenShield?.locked)
            return false;
        // Nothing to see while faded to black.
        if (this._lightboxes().some(l => l.active))
            return false;
        const mode = global.backend.get_monitor_manager().get_power_save_mode?.();
        // Rendering behind a powered-down panel is wasted work.
        return mode === undefined || mode === Meta.PowerSaveMode.ON ||
            mode === Meta.PowerSaveMode.UNSUPPORTED;
    }

    _sync() {
        if (this._shouldRun())
            this._start();
        else
            this._stop();
    }

    _start() {
        if (this._group || this._pollId)
            return;

        const dialog = Main.screenShield._dialog;
        if (!dialog?._backgroundGroup) {
            if (this._pollTries++ < DIALOG_POLL_TRIES) {
                this._pollId = GLib.timeout_add(GLib.PRIORITY_DEFAULT, DIALOG_POLL_MS, () => {
                    this._pollId = 0;
                    this._sync();
                    return GLib.SOURCE_REMOVE;
                });
            } else {
                console.warn('starry-lockscreen: unlock dialog not found');
            }
            return;
        }
        this._pollTries = 0;

        // A fixed-layout container mirrors how UnlockDialog positions its own
        // per-monitor backgrounds, and sits between them and the clock.
        this._group = new Clutter.Actor();
        dialog.insert_child_above(this._group, dialog._backgroundGroup);
        this._group.connect('destroy', () => {
            // The dialog is destroyed on unlock, taking our actors with it.
            this._group = null;
        });

        for (const monitor of Main.layoutManager.monitors) {
            const sky = new MonitorSky(this._feedPath, monitor,
                gone => (this._skies = this._skies.filter(s => s !== gone)));
            this._group.add_child(sky.actor);
            this._skies.push(sky);
        }
    }

    _stop() {
        if (this._pollId) {
            GLib.source_remove(this._pollId);
            this._pollId = 0;
        }
        this._pollTries = 0;
        for (const sky of [...this._skies])
            sky.destroy();
        this._skies = [];
        this._group?.destroy();
        this._group = null;
    }
}
