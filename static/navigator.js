const dialog = document.querySelector('#navigator');
const launch = document.querySelector('#launch');
const nav = document.querySelector('#destinations');
const screen = document.querySelector('#screen');
const status = dialog.querySelector('[role=status]');
const links = [...nav.querySelectorAll('a')];
let term, fit, ready, app;
const controls = dialog.querySelector('#terminal-controls');
const page = dialog.querySelector('#terminal-page');
function updateControls() {
    const canGoBack = app.mode !== 'menu' || app.history.length > 0 || !!app.input;
    const label = dialog.querySelector('#terminal-label');
    label.disabled = !canGoBack;
    label.textContent = canGoBack ? '← back' : 'Navigation';
    if (controls.dataset.mode === app.mode) return;
    controls.dataset.mode = app.mode;
    const menu = app.mode === 'menu';
    page.hidden = menu || !app.page;
    if (!page.hidden) page.href = app.page;
    controls.replaceChildren();
    const keys = app.mode === 'game' ? [...'1234567890', 'u'] :
        ['read', 'radar'].includes(app.mode) ? ['↑', '↓'] : [];
    controls.hidden = !keys.length || !matchMedia('(pointer: coarse)').matches;
    for (const key of keys) {
        const button = document.createElement('button');
        button.textContent = key;
        button.onclick = () => app.key(key === '↑' ? 'k' : key === '↓' ? 'j' : key);
        controls.append(button);
    }
}
async function read(item) {
    const response = await fetch(item.url);
    if (!response.ok) throw Error();
    const doc = new DOMParser().parseFromString(await response.text(), 'text/html');
    const body = doc.querySelector('.post-content');
    for (const el of body.querySelectorAll('p, h2, h3, pre, li, tr, br')) el.before('\n');
    return body.textContent;
}

async function setup() {
    // The pinned browser bundle embeds Ghostty's VT WebAssembly module.
    const [ghostty, { TerminalApp }] = await Promise.all([
        import('./vendor/ghostty-web-0.4.0/ghostty-web.js'), import('./terminal/app.js?h=1cf75e945871bce42136'),
    ]);
    await ghostty.init();
    screen.replaceChildren();
    term = new ghostty.Terminal({
        fontSize: 14, fontFamily: 'Menlo, monospace', scrollback: 0,
        theme: { background: '#191917', foreground: '#faf8f2', cursor: '#ff8977' },
    });
    fit = new ghostty.FitAddon();
    term.loadAddon(fit);
    term.open(screen);
    app = new TerminalApp({
        entries: links.map(a => ({
            name: a.textContent.replace('↗', ''), kind: a.dataset.kind || 'pages',
            url: new URL(a.href), alias: a.dataset.alias || '',
        })),
        read,
        puzzles: async () => {
            const response = await fetch('/terminal/puzzles.txt');
            if (!response.ok) throw Error();
            return (await response.text()).trim().split(/\s+/);
        },
        close: () => dialog.close(),
        open: url => { dialog.close(); location.assign(url.href); },
        write: frame => term.write(frame),
        help: (hint, label) => {
            updateControls();
            dialog.querySelector('.terminal-help').textContent = hint;
            status.textContent = label;
        },
    });
    const canvas = screen.querySelector('canvas');
    canvas.addEventListener('wheel', event => {
        if (!['read','radar','menu'].includes(app.mode)) return;
        event.preventDefault();
        app.key(event.deltaY < 0 ? '\x1b[A' : '\x1b[B');
    }, { passive: false });
    function resultAt(event) {
        const box = canvas.getBoundingClientRect();
        const row = Math.floor((event.clientY - box.top) * term.rows / box.height);
        return app.visible[row - app.firstRow];
    }
    canvas.addEventListener('mousemove', event => {
        canvas.style.cursor = resultAt(event) ? 'pointer' : 'text';
    });
    let pressed;
    screen.addEventListener('pointerdown', event => {
        if (app.mode === 'game') {
            const rect = canvas.getBoundingClientRect();
            const row = Math.floor((event.clientY - rect.top) * term.rows / rect.height) - 1;
            const col = Math.floor((event.clientX - rect.left) * term.cols / rect.width);
            if (row >= 0 && row < 11 && row % 4 !== 3 && col >= 0 && col < 29 && col % 10 !== 9) {
                app.game.cursor = (row - Math.floor(row / 4)) * 9 +
                    Math.floor(col / 10) * 3 + Math.floor((col % 10) / 3);
                app.draw();
            }
        }
        pressed = resultAt(event);
    }, true);
    screen.addEventListener('pointerup', event => {
        const item = resultAt(event);
        if (item && item === pressed && event.button === 0 && !term.hasSelection()) app.visit(item);
        pressed = null;
    }, true);
    term.onData(data => app.key(data));
    term.onResize(() => app.resize(term.cols, term.rows));
    new ResizeObserver(() => { if (dialog.open) fit.fit(); }).observe(screen);
}

async function openTerminal() {
    if (dialog.open) return;
    dialog.showModal();
    if (!ready) screen.textContent = 'Loading terminal…';
    try {
        ready ??= setup();
        await ready;
        if (!dialog.open) return;
        fit.fit();
        app.resize(term.cols, term.rows);
        app.menu();
        term.focus();
    } catch {
        if (dialog.open) {
            dialog.close();
            nav.showPopover();
        }
        ready = null;
    }
}

launch.removeAttribute('popovertarget');
launch.onclick = openTerminal;
dialog.addEventListener('close', () => app?.dispose());
dialog.querySelector('#terminal-label').onclick = () => { app?.back(); term?.focus(); };
dialog.querySelector('[aria-label="Close terminal"]').onclick = () => dialog.close();
dialog.addEventListener('click', event => {
    const box = dialog.getBoundingClientRect();
    if (event.clientX < box.left || event.clientX > box.right ||
        event.clientY < box.top || event.clientY > box.bottom) dialog.close();
});
document.addEventListener('keydown', event => {
    if (event.metaKey || event.ctrlKey || event.altKey || event.isComposing) return;
    if (dialog.open) {
        if (event.key === 'Escape') {
            if (app) app.back();
            else dialog.close();
        } else if (event.key === 'Tab' && !event.shiftKey && app?.mode === 'menu' && screen.contains(event.target)) {
            app.key('\t');
        } else return;
        event.preventDefault();
        event.stopPropagation();
    } else if (event.key === '/' && !event.target.closest('input, textarea, select, [contenteditable]')) {
        event.preventDefault();
        openTerminal();
    }
}, true);
