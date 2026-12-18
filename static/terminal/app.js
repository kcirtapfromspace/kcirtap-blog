import { feed, radar } from './radar.js';

const red = '\x1b[38;2;255;137;119m';
const reset = '\x1b[0m';
export const clean = text => text.replace(/[\x00-\x1f\x7f-\x9f]/g, ' ').trim();
const arrows = { '\x1b[A': 'k', '\x1b[B': 'j', '\x1b[C': 'l', '\x1b[D': 'h' };

export function wrap(text, width) {
    return text.split('\n').flatMap(line => {
        const lines = [];
        let row = '';
        for (let word of clean(line).split(/\s+/)) {
            if (row && row.length + word.length + 1 > width) {
                lines.push(row);
                row = '';
            }
            while (word.length > width) {
                lines.push(word.slice(0, width));
                word = word.slice(width);
            }
            row += (row ? ' ' : '') + word;
        }
        return [...lines, row];
    });
}

export class Board {
    constructor(puzzle) {
        this.initial = puzzle;
        this.cells = [...puzzle];
        this.cursor = puzzle.indexOf('.');
        this.history = [];
    }

    key(key) {
        const i = this.cursor;
        if (key === 'u') {
            const last = this.history.pop();
            if (last) {
                this.cursor = last.i;
                this.cells[last.i] = last.value;
            }
        } else if (['h','j','k','l'].includes(key)) {
            const x = (i % 9 + 9 + (key === 'l') - (key === 'h')) % 9;
            const y = (Math.floor(i / 9) + 9 + (key === 'j') - (key === 'k')) % 9;
            this.cursor = y * 9 + x;
        } else if (this.initial[i] === '.' && /^[1-9 0\x7f]$/.test(key)) {
            this.history.push({ i, value: this.cells[i] });
            if (this.history.length > 500) this.history.shift();
            this.cells[i] = /[1-9]/.test(key) ? key : '.';
        }
    }

    conflict(i) {
        const row = n => Math.floor(n / 9);
        const box = n => Math.floor(n / 27) * 3 + Math.floor(n % 9 / 3);
        return this.cells[i] !== '.' && this.cells.some((v, j) => i !== j && v === this.cells[i] &&
            (i % 9 === j % 9 || row(i) === row(j) || box(i) === box(j)));
    }

    lines() {
        const lines = [];
        let bad = false;
        for (let y = 0; y < 9; y++) {
            if (y && !(y % 3)) lines.push('---------+---------+---------');
            let row = '';
            for (let x = 0; x < 9; x++) {
                if (x && !(x % 3)) row += '|';
                const i = y * 9 + x;
                const conflict = this.conflict(i);
                bad ||= conflict;
                const color = conflict ? red : this.initial[i] === '.' ? '\x1b[36m' : '';
                row += color + (this.cursor === i ? '\x1b[7m' : '') + ' ' + this.cells[i] + ' ' + reset;
            }
            lines.push(row);
        }
        lines.push(bad ? 'Conflict · u undo' : this.cells.includes('.') ? '1-9 fill · 0 clear · u undo' : 'Solved! Nicely done.');
        return lines;
    }
}

// These are scripted observations, never commands executed on a host.
const lab = {
    'kubectl get pods': 'NAME     READY   STATUS\nweb-1    1/1     Running\nweb-2    1/1     Running',
    'kubectl get pods --show-labels': 'web-1   app=web\nweb-2   app=web',
    'kubectl describe svc web': 'Selector: app=api\nPort: 80 -> 8080\nEndpoints: <none>',
    'kubectl get endpoints': 'web    <none>',
    'kubectl get svc': 'web    ClusterIP   80/TCP',
    'hint': 'Compare the service selector to the pod labels. Try kubectl get pods --show-labels.',
    'fix app=web': '200 OK · Eventually correct!\nThe pods were healthy. The service selected app=api, so it had no backends. Matching app=web restored both endpoints.',
};

export class TerminalApp {
    constructor({ entries, write, read, puzzles, open, close, help, fetchRadar = feed }) {
        Object.assign(this, { write, read, puzzles, open, close, help, fetchRadar });
        this.entries = entries.map(item => ({ ...item, name: clean(item.name) }));
        this.entries.unshift({ name: 'Eventually Correct', kind: 'lab', alias: 'lab 503' });
        const folder = (name, children) => ({ name, children, kind: 'folder' });
        const byKind = kind => this.entries.filter(item => item.kind === kind);
        const interactive = item => item.kind === 'lab' || ['/sudoku/', '/radar/'].includes(item.url?.pathname);
        const posts = folder('Posts', byKind('posts'));
        const tags = folder('Tags', byKind('tags'));
        this.root = [
            folder('Writing', [posts, tags]),
            folder('Projects', byKind('projects').filter(item => !interactive(item))),
            folder('Playground', this.entries.filter(interactive)),
            ...byKind('pages').filter(item => !['Writing', 'Tags'].includes(item.name)),
        ];
        this.folders = [...this.root.filter(item => item.children), posts, tags];
        this.history = [];
        this.cols = 80;
        this.rows = 24;
        this.visible = [];
        this.mode = 'menu';
        this.input = '';
        this.index = 0;
        this.offset = 0;
        this.serial = 0;
    }

    dispose() {
        clearInterval(this.timer);
        this.serial++;
    }

    resize(cols, rows) {
        this.cols = Math.max(20, Math.min(160, cols || 80));
        this.rows = Math.max(6, Math.min(60, rows || 24));
        this.draw();
    }

    search() {
        const query = this.input.toLowerCase().trim().replace(/^(?:ls|cd|open|go)\s+/, '')
            .replace(/^~?\//, '').replace(/\/$/, '').replace(/^read\b/, 'posts').replace(/^whoami$/, 'about');
        const current = this.history[this.history.length - 1];
        if (!query) return current ? current.item.children : this.root;
        const [, group, text] = /^(?:(posts|writing|tags|projects)(?:[ /]+|$))?(.*)$/.exec(query);
        const kind = group === 'writing' ? 'posts' : group;
        if (group && !text && !current) return this.folders.filter(item => item.name.toLowerCase() === group);
        const source = current && (!kind || !text) ? current.item.children : [...this.folders,
            ...this.entries.filter(item => item.kind !== 'pages' || !['Writing', 'Tags'].includes(item.name))];
        return source.filter(item => {
            if (group && !text) return item.name.toLowerCase() === group;
            if (kind && item.kind !== kind) return false;
            const words = [item.name, item.alias, item.url?.pathname,
                item.url?.hostname].join(' ').toLowerCase();
            return text.split(/\s+/).every(word => words.includes(word));
        });
    }

    menu(value = '') {
        this.history = [];
        this.showMenu(value);
    }

    back() {
        if (this.mode !== 'menu') return this.showMenu(this.input, this.index);
        if (this.input) return this.showMenu('');
        const parent = this.history.pop();
        if (parent) return this.showMenu(parent.input, parent.index);
        this.close();
    }

    showMenu(value, index = 0) {
        this.dispose();
        this.mode = 'menu';
        this.input = value;
        this.index = index;
        this.offset = 0;
        this.draw();
    }

    async visit(item) {
        if (!item) return;
        if (item.children) {
            this.history.push({ item, input: this.input, index: this.index });
            return this.showMenu('');
        }
        this.dispose();
        const serial = this.serial;
        this.offset = 0;
        this.title = item.name;
        this.page = item.url?.href;
        const path = item.url?.pathname;
        if (item.kind === 'lab') {
            this.mode = 'lab';
            this.command = '';
            this.text = 'Incident 001 · simulated\nThe site returns 503. Find the cause.\nType help for commands.';
        } else if (path === '/radar/') {
            this.mode = 'radar';
            const refresh = async () => {
                const data = await this.fetchRadar().catch(() => ({ error: true }));
                if (serial !== this.serial) return;
                this.data = data;
                this.draw();
            };
            this.data = null;
            this.timer = setInterval(refresh, 5000);
            refresh();
        } else if (path === '/sudoku/') {
            this.mode = 'game';
            const day = Math.floor(Date.now() / 86400000);
            this.title = 'Sudoku · ' + new Date().toISOString().slice(0, 10);
            if (this.day !== day) {
                this.mode = 'read';
                this.text = 'Loading puzzle…';
                this.draw();
                try {
                    const list = await this.puzzles();
                    if (serial !== this.serial) return;
                    const puzzle = list[day % list.length];
                    if (!/^[.1-9]{81}$/.test(puzzle)) throw Error();
                    this.game = new Board(puzzle);
                    this.day = day;
                    this.mode = 'game';
                } catch {
                    if (serial !== this.serial) return;
                    this.text = 'Puzzle unavailable. Try again later.';
                }
            }
        } else if (item.kind === 'posts' || path === '/about/') {
            this.mode = 'read';
            this.text = 'Loading…';
            this.draw();
            const text = await this.read(item).catch(() => 'Unable to load this article.');
            if (serial !== this.serial) return;
            this.text = text + '\n\n' + item.url.href;
        } else if (this.open) {
            this.open(item.url);
            return;
        } else if (item.name === 'Home') return this.menu();
        else {
            this.mode = 'read';
            this.text = item.url.href;
            if (item.kind === 'tags') {
                const tagged = this.entries.filter(p => p.tags?.includes(item.name));
                this.text += '\n\n' + tagged.map(p => p.name + '\n' + p.url.href).join('\n\n');
            }
        }
        this.draw();
    }

    key(key) {
        if (key === '\x03' || key === '\x04') return this.close();
        if (key === '\x1b' || (this.mode !== 'menu' && key === 'q' && this.mode !== 'lab')) {
            return this.back();
        }
        const direction = arrows[key] || key;
        if (this.mode === 'game') this.game.key(direction);
        else if (this.mode === 'read' || this.mode === 'radar') {
            const step = this.rows - 3;
            const delta = { j: 1, k: -1, ' ': step, '\x1b[6~': step, '\x1b[5~': -step, b: -step };
            this.offset = Math.max(0, this.offset + (Object.hasOwn(delta, direction) ? delta[direction] : 0));
        } else {
            const field = this.mode === 'menu' ? 'input' : 'command';
            if (key === '\r' || key === '\n') {
                if (this.mode === 'menu') return this.visit(this.matches[this.index]);
                const command = this.command.trim();
                if (['q','exit'].includes(command)) return this.back();
                this.text = command === 'help' ? Object.keys(lab).filter(x => !x.startsWith('fix')).join('\n') +
                    '\nfix app=<label>\nq to return' : Object.hasOwn(lab, command) ? lab[command] : 'Try help or hint.';
                this.command = '';
            } else if (this.mode === 'menu' && ['\x1b[A','\x1b[B'].includes(key)) {
                const size = this.matches.length || 1;
                this.index = (this.index + (direction === 'j' ? 1 : -1) + size) % size;
            } else {
                if (key === '\x7f' || key === '\b') this[field] = this[field].slice(0, -1);
                else if (key === '\x15') this[field] = '';
                else if (key === '\t' && this.mode === 'menu') this.input = this.matches[this.index]?.name || '';
                else if (!/[\x00-\x1f\x7f-\x9f]/.test(key)) this[field] = (this[field] + key).slice(0,120);
                this.index = 0;
            }
        }
        this.draw();
    }

    draw() {
        const w = this.cols - 1, h = this.rows - 1;
        const lines = [];
        let cursor = '', hint = '↑ ↓ scroll · q back';
        this.visible = [];
        const prompt = text => {
            const part = text.slice(-(w - 3));
            lines.push(red + '$ ' + reset + part);
            cursor = '\x1b[' + lines.length + ';' + (part.length + 3) + 'H\x1b[?25h';
        };
        if (this.mode === 'menu') {
            this.matches = this.search();
            const section = this.history.map(entry => entry.item.name).join(' / ');
            hint = section || this.input ? '↑ ↓ select · enter open · esc back' : '↑ ↓ select · enter open · type to search';
            if (!section && !this.input && h >= 13 && w >= 26) {
                lines.push('       /\\    ' + red + '●' + reset, '   /\\/  \\_/\\   kcirtap.io', '  /          \\');
            }
            if (section) lines.push(section.slice(0, w));
            prompt(this.input);
            lines.push('');
            this.firstRow = lines.length;
            const start = Math.max(0, this.index - (h - lines.length) + 1);
            this.visible = this.matches.slice(start, start + h - lines.length);
            if (!this.visible.length) lines.push('No matches');
            for (const item of this.visible) {
                const active = item === this.matches[this.index];
                const suffix = item.children ? ' ›' : this.input && !section && w >= 40 ? '  ' + item.kind : '';
                const room = w - 2 - suffix.length;
                const name = item.name.length > room ? item.name.slice(0, room - 1) + '…' : item.name;
                lines.push((active ? red + '> ' : '  ') + (name + suffix) + reset);
            }
        } else {
            lines.push(red + this.title.slice(0, w) + reset);
            if (this.mode === 'game') {
                hint = 'arrows · 1-9 fill · q back';
                if (w < 29 || h < 13) lines.push('Enlarge to 30 × 14');
                else lines.push(...this.game.lines());
            } else if (this.mode === 'radar') {
                this.offset = Math.min(this.offset, Math.max(0, (this.data?.planes?.length || 0) - 1));
                lines.push(...radar(this.data, w, h - 1, this.offset));
            } else if (this.mode === 'lab') {
                hint = 'help · esc back';
                lines.push(...wrap(this.text, w).slice(0, h - 2));
                prompt(this.command);
            } else {
                const body = wrap(this.text, w);
                this.offset = Math.min(this.offset, Math.max(0, body.length - h + 1));
                lines.push(...body.slice(this.offset, this.offset + h - 1));
                hint = '↑ ↓ scroll · space page · q back';
            }
        }
        this.help(hint, this.mode === 'menu' ? this.matches[this.index]?.name || 'No matches' : this.title);
        this.write('\x1b[?25l\x1b[H\x1b[2J' + lines.slice(0,h).join('\r\n') + cursor);
    }
}
