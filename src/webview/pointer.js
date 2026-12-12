(point, delta) => {
    const [x, y] = point ?? [innerWidth / 2, innerHeight / 2];
    const target = document.elementFromPoint(x, y);
    if (!target) throw Error('point outside viewport');
    const init = {clientX: x, clientY: y, bubbles: true, cancelable: true, composed: true};
    if (!delta) {
        const key = Symbol.for('herdr.browser.pointer');
        const previous = document[key]?.deref();
        const send = (el, type, relatedTarget, bubbles = true) => {
            const options = {...init, relatedTarget, bubbles, cancelable: bubbles};
            el.dispatchEvent(new PointerEvent('pointer' + type, {
                ...options, pointerType: 'mouse', pointerId: 1, isPrimary: true, button: -1
            }));
            el.dispatchEvent(new MouseEvent('mouse' + type, options));
        };
        if (previous !== target) {
            if (previous?.isConnected) {
                send(previous, 'out', target);
                for (let el = previous; el && !el.contains(target); el = el.parentElement)
                    send(el, 'leave', target, false);
            }
            send(target, 'over', previous);
            const entered = [];
            for (let el = target; el && !el.contains(previous ?? null); el = el.parentElement)
                entered.push(el);
            for (const el of entered.reverse()) send(el, 'enter', previous, false);
            document[key] = new WeakRef(target);
        }
        send(target, 'move', null);
        return {x, y, tag: target.localName, id: target.id, synthetic: true};
    }
    const remainder = (requested, moved) => Math.sign(requested) * Math.max(0,
        Math.abs(requested) - Math.max(0, moved * Math.sign(requested)));
    let [dx, dy] = delta;
    const wheel = new WheelEvent('wheel', {...init, deltaX: dx, deltaY: dy});
    if (!target.dispatchEvent(wheel)) return {canceled: true};
    for (let el = target; el && el !== document.scrollingElement && (dx || dy); el = el.parentElement) {
        const style = getComputedStyle(el);
        const sx = /^(auto|scroll|overlay)$/.test(style.overflowX) && el.scrollWidth > el.clientWidth;
        const sy = /^(auto|scroll|overlay)$/.test(style.overflowY) && el.scrollHeight > el.clientHeight;
        if (!sx && !sy) continue;
        const left = el.scrollLeft, top = el.scrollTop;
        el.scrollBy({left: sx ? dx : 0, top: sy ? dy : 0, behavior: 'instant'});
        if (sx) dx = style.overscrollBehaviorX === 'auto' ? remainder(dx, el.scrollLeft - left) : 0;
        if (sy) dy = style.overscrollBehaviorY === 'auto' ? remainder(dy, el.scrollTop - top) : 0;
    }
    if (dx || dy) window.scrollBy({left: dx, top: dy, behavior: 'instant'});
    return {scrollX, scrollY, canceled: false};
}
