([x, y], [toX, toY]) => {
    const source = document.elementFromPoint(x, y);
    if (!source || !document.elementFromPoint(toX, toY)) throw Error('point outside viewport');
    const send = (target, type, clientX, clientY) => {
        const options = {clientX, clientY, buttons: type === 'up' ? 0 : 1,
            bubbles: true, cancelable: true, composed: true};
        target.dispatchEvent(new PointerEvent('pointer' + type, {...options,
            pointerType: 'mouse', pointerId: 1, isPrimary: true, button: type === 'move' ? -1 : 0}));
        target.dispatchEvent(new MouseEvent('mouse' + type, options));
    };
    send(source, 'down', x, y);
    try {
        for (let i = 1; i <= 12; i++) {
            const a = x + (toX - x) * i / 12, b = y + (toY - y) * i / 12;
            send(document.elementFromPoint(a, b) ?? document, 'move', a, b);
        }
    } finally {
        send(document.elementFromPoint(toX, toY) ?? document, 'up', toX, toY);
    }
    return {synthetic: true};
}
