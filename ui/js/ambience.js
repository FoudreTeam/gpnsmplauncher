// Ambiance : décors en fondu et poussière lumineuse (pixels dorés et cyan) qui monte du portail.

const BACKGROUNDS = [1, 0, 3, 2].map(i => `img/bg/${i}.webp`);

/** Poussière lumineuse dans un canvas. */
export function startMotes(canvas, { calm = false, density = 11000 } = {}) {
    const ctx = canvas.getContext('2d');
    let w = 0, h = 0, motes = [], paused = calm, last = performance.now();
    let mouseX = 0, mouseY = 0, px = 0, py = 0;

    const spawn = anywhere => {
        const depth = Math.random();
        return {
            x: Math.random() * w, y: anywhere ? Math.random() * h : h + 8, depth,
            size: Math.round(1 + depth * 2.6),
            vy: 5 + depth * 17, sway: Math.random() * 6.28, sp: 0.3 + Math.random() * 0.7,
            gold: Math.random() < 0.68, tw: Math.random() * 6.28,
        };
    };

    function resize() {
        const dpr = Math.min(window.devicePixelRatio || 1, 2);
        w = canvas.clientWidth; h = canvas.clientHeight;
        canvas.width = Math.round(w * dpr); canvas.height = Math.round(h * dpr);
        ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
        motes = Array.from({ length: Math.min(150, Math.round((w * h) / density)) }, () => spawn(true));
        draw(last, 0);
    }

    function draw(t, dt) {
        ctx.clearRect(0, 0, w, h);
        px += (mouseX - px) * 0.04; py += (mouseY - py) * 0.04;
        for (let i = 0; i < motes.length; i++) {
            let m = motes[i];
            m.y -= m.vy * dt;
            if (m.y < -10) m = motes[i] = spawn(false);
            const x = m.x + Math.sin(m.sway + t * 0.0004 * m.sp) * 22 + px * m.depth * 16;
            const y = m.y + py * m.depth * 10;
            const fade = Math.min(1, (h - m.y) / 90, m.y / (h * 0.35));
            const a = Math.max(0, fade) * (0.3 + 0.7 * m.depth) * (0.65 + 0.35 * Math.sin(m.tw + t * 0.002 * m.sp));
            const rgb = m.gold ? '255, 210, 130' : '96, 222, 255';
            ctx.fillStyle = `rgba(${rgb}, ${a * 0.16})`;
            ctx.fillRect(x - m.size * 1.5, y - m.size * 1.5, m.size * 4, m.size * 4);
            ctx.fillStyle = `rgba(${rgb}, ${a})`;
            ctx.fillRect(x, y, m.size, m.size);
        }
    }

    function loop(t) {
        const dt = Math.min(0.05, (t - last) / 1000);
        last = t;
        if (!paused && !document.hidden) draw(t, dt);
        requestAnimationFrame(loop);
    }

    window.addEventListener('resize', resize);
    window.addEventListener('mousemove', e => {
        mouseX = (e.clientX / window.innerWidth - 0.5) * 2;
        mouseY = (e.clientY / window.innerHeight - 0.5) * 2;
    });
    resize();
    requestAnimationFrame(loop);
    return { setCalm(v) { paused = v; if (v) draw(performance.now(), 0); } };
}

export function startAmbience() {
    const motes = startMotes(document.getElementById('motes'));
    const holder = document.querySelector('.bg-slides');
    const slides = BACKGROUNDS.map(src => {
        const d = document.createElement('div');
        d.className = 'slide';
        d.style.backgroundImage = `url(${src})`;
        holder.appendChild(d);
        return d;
    });
    let index = 0;
    const next = () => {
        slides.forEach((s, i) => s.classList.toggle('on', i === index));
        // Relance le lent zoom sur la nouvelle image.
        const cur = slides[index];
        cur.style.animation = 'none'; void cur.offsetWidth; cur.style.animation = '';
        index = (index + 1) % slides.length;
    };
    next();
    setInterval(next, 18000);
    return motes;
}
