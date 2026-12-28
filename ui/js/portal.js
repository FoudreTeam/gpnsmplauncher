// Le portail de GPN SMP : un cadre en pierre lumineuse et sa surface cyan, dessinés pixel par pixel.
// Sert au logo animé du chargement, à la connexion et au mini launcher.

const NS = 'http://www.w3.org/2000/svg';
const COLS = 4, ROWS = 5, PX = 4;         // blocs du cadre, pixels par bloc
const S = 10;                             // taille d'un pixel dans le dessin

// Tirage stable : le dessin est le même à chaque ouverture.
const rnd = n => { const x = Math.sin(n * 127.1 + 311.7) * 43758.5453; return x - Math.floor(x); };

function rect(x, y, fill, cls, delay) {
    const r = document.createElementNS(NS, 'rect');
    r.setAttribute('x', x * S); r.setAttribute('y', y * S);
    r.setAttribute('width', S + 0.4); r.setAttribute('height', S + 0.4);
    r.setAttribute('fill', fill);
    if (cls) r.setAttribute('class', cls);
    if (delay != null) r.style.animationDelay = `${delay.toFixed(2)}s`;
    return r;
}

/** Remplit un <svg>. Avec `animate`, les blocs se posent un par un puis le portail s'allume. */
export function drawPortal(svg, { animate = false } = {}) {
    svg.setAttribute('viewBox', `${-S} ${-S} ${(COLS * PX + 2) * S} ${(ROWS * PX + 2) * S}`);
    svg.setAttribute('aria-hidden', 'true');
    svg.classList.add('portal');
    svg.classList.toggle('building', animate);
    svg.replaceChildren();

    // Ordre de pose : la base, les montants, puis le linteau.
    const blocks = [];
    for (let r = ROWS - 1; r >= 0; r--) {
        for (let c = 0; c < COLS; c++) {
            if (r === 0 || r === ROWS - 1 || c === 0 || c === COLS - 1) blocks.push([c, r]);
        }
    }
    const step = 0.085;
    const lit = animate ? 0.25 + blocks.length * step + 0.3 : 0;

    const surface = document.createElementNS(NS, 'g');
    surface.setAttribute('class', 'surface');
    const w = (COLS - 2) * PX, h = (ROWS - 2) * PX;
    for (let y = 0; y < h; y++) {
        for (let x = 0; x < w; x++) {
            const n = 0.5 + 0.5 * Math.sin(x * 0.9 + Math.sin(y * 0.7) * 1.6 + y * 0.45);
            const k = n * 0.7 + rnd(x + y * 31) * 0.3;
            const fill = k > 0.84 ? '#c9f6ff' : k > 0.62 ? '#3ed6fa' : k > 0.4 ? '#1398dc' : k > 0.22 ? '#0b55a8' : '#072a5e';
            const d = Math.hypot(x - (w - 1) / 2, y - (h - 1) / 2);
            surface.append(rect(x + PX, y + PX, fill, 'px', lit + d * 0.07 + rnd(x * 7 + y) * 0.08));
        }
    }
    svg.append(surface);

    blocks.forEach(([c, r], i) => {
        const g = document.createElementNS(NS, 'g');
        g.setAttribute('class', 'block');
        g.style.animationDelay = `${(0.25 + i * step).toFixed(2)}s`;
        for (let y = 0; y < PX; y++) {
            for (let x = 0; x < PX; x++) {
                const k = rnd((c * PX + x) * 13 + (r * PX + y) * 57);
                // Bord bas/droit plus sombre et coin clair : chaque bloc reste lisible, même en petit.
                const edge = x === PX - 1 || y === PX - 1;
                const fill = edge ? (k > 0.5 ? '#b8752c' : '#9c5d20')
                    : x === 0 && y === 0 ? '#fff6d6'
                    : k > 0.72 ? '#fff0c0' : k > 0.3 ? '#ffd27c' : '#f0b356';
                g.append(rect(c * PX + x, r * PX + y, fill));
            }
        }
        svg.append(g);
    });
    return lit;
}
