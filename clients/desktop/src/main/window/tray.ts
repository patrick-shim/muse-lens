import { Menu, nativeImage, nativeTheme, screen, Tray } from 'electron';
import { iconPixels } from '../../shared/icons';
import { iconForm, menuEntries, plainSentence, type IconForm, type MenuAction } from '../../shared/presentation';
import { PRODUCT_NAME } from '../../shared/release';
import type { AppView } from '../../shared/view';

function image(form: IconForm) {
  const mac = process.platform === 'darwin';
  const result = nativeImage.createEmpty();
  // Menu bar: 16 and 32 px. Windows builds the notification icon from one bitmap only, so
  // it is drawn at the size the display asks for, from 16 to 48.
  const exact = Math.min(48, Math.max(16, Math.round(16 * screen.getPrimaryDisplay().scaleFactor)));
  for (const size of mac ? [16, 32] : [exact]) {
    const pixels = iconPixels(form, size, mac);
    // Electron reads raw pixels as BGRA with the color already multiplied by alpha.
    const bitmap = Buffer.alloc(pixels.length);
    for (let i = 0; i < pixels.length; i += 4) {
      const alpha = pixels[i + 3]! / 255;
      bitmap[i] = Math.round(pixels[i + 2]! * alpha);
      bitmap[i + 1] = Math.round(pixels[i + 1]! * alpha);
      bitmap[i + 2] = Math.round(pixels[i]! * alpha);
      bitmap[i + 3] = pixels[i + 3]!;
    }
    result.addRepresentation({ scaleFactor: mac ? size / 16 : 1, width: size, height: size, buffer: bitmap });
  }
  if (mac) result.setTemplateImage(true);
  return result;
}

/** Keeps the icon and the menu in step, at most once a second. */
export class TrayIcon {
  #tray: Tray;
  #form: IconForm = 'idle';
  #menu = '';
  #view: AppView;
  #last = 0;
  #timer: ReturnType<typeof setTimeout> | undefined;

  constructor(
    view: AppView,
    private act: (action: MenuAction) => void,
  ) {
    this.#view = view;
    this.#tray = new Tray(image(this.#form));
    // Windows: left opens the window, right opens the menu. macOS opens the menu.
    if (process.platform === 'win32') this.#tray.on('click', () => act('open'));
    nativeTheme.on('updated', this.#draw);
    screen.on('display-metrics-changed', this.#rescale);
    this.#draw();
  }

  update(view: AppView) {
    this.#view = view;
    if (this.#timer) return;
    const wait = Math.max(0, this.#last + 1000 - Date.now());
    this.#timer = setTimeout(() => {
      this.#timer = undefined;
      this.#draw();
    }, wait);
  }

  destroy() {
    clearTimeout(this.#timer);
    nativeTheme.removeListener('updated', this.#draw);
    screen.removeListener('display-metrics-changed', this.#rescale);
    this.#tray.destroy();
  }

  #rescale = () => {
    if (!this.#tray.isDestroyed()) this.#tray.setImage(image(this.#form));
  };

  #draw = () => {
    if (this.#tray.isDestroyed()) return;
    this.#last = Date.now();
    const form = iconForm(this.#view.run);
    if (form !== this.#form) {
      this.#form = form;
      this.#tray.setImage(image(form));
    }
    this.#tray.setToolTip(`${PRODUCT_NAME} · ${plainSentence(this.#view)}`);
    const entries = menuEntries(this.#view);
    const next = JSON.stringify(entries);
    // Setting the same menu again could close or reorder an open one.
    if (next === this.#menu) return;
    this.#menu = next;
    this.#tray.setContextMenu(
      Menu.buildFromTemplate(
        entries.flatMap(({ label, action, apart }) => [
          ...(apart ? [{ type: 'separator' as const }] : []),
          action ? { label, click: () => this.act(action) } : { label, enabled: false },
        ]),
      ),
    );
  };
}
