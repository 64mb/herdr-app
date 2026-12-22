if (globalThis.herdrCancelPick) {
    globalThis.herdrCancelPick();
    return null;
}
return await new Promise(resolve => {
    const shield = document.createElement('div');
    shield.style.cssText = 'all:initial!important;position:fixed!important;inset:0!important;z-index:2147483647!important;pointer-events:auto!important;cursor:crosshair!important';
    const box = document.createElement('div');
    box.style.cssText = 'position:fixed;z-index:2147483647;pointer-events:none;outline:2px solid #3377ff;background:#3377ff19;border-radius:4px';
    shield.append(box);
    document.documentElement.append(shield);
    const target = event => document.elementsFromPoint(event.clientX, event.clientY)
        .find(node => node !== shield && node !== box);
    const block = event => {
        event.preventDefault();
        event.stopImmediatePropagation();
    };
    const blocked = ['pointerdown', 'pointerup', 'mousedown', 'mouseup', 'auxclick', 'contextmenu'];
    const move = event => {
        const rect = target(event)?.getBoundingClientRect();
        if (!rect) return;
        Object.assign(box.style, {left:rect.x+'px', top:rect.y+'px', width:rect.width+'px', height:rect.height+'px'});
    };
    const finish = result => {
        shield.remove();
        for (const type of blocked) removeEventListener(type, block, true);
        clearTimeout(timeout);
        delete globalThis.herdrCancelPick;
        removeEventListener('pointermove', move, true);
        removeEventListener('click', click, true);
        removeEventListener('keydown', key, true);
        removeEventListener('pagehide', cancel, true);
        resolve(result);
    };
    const cancel = () => finish(null);
    const key = e => {
        if (e.key === 'Escape') { e.stopImmediatePropagation(); e.preventDefault(); cancel(); }
    };
    const click = event => {
        if (!event.isTrusted) return;
        block(event);
        const el = target(event);
        if (!el) return cancel();
        const rect = el.getBoundingClientRect();
        const path = [];
        for (let node=el; node && path.length<5; node=node.parentElement) {
            let nth=1;
            for (let sibling=node.previousElementSibling; sibling; sibling=sibling.previousElementSibling)
                if (sibling.localName===node.localName) nth++;
            path.unshift(node.localName+':nth-of-type('+nth+')');
        }
        const role=el.getAttribute('role');
        const info=role && /^[a-z]{1,30}$/.test(role) ? ' ('+role+')' : '';
        const bounds=[rect.x,rect.y,rect.width,rect.height].map(Math.round);
        finish(path.join(' > ')+info+' · x,y,w,h '+bounds.join(', '));
    };
    const timeout=setTimeout(cancel,60000);
    globalThis.herdrCancelPick=cancel;
    for (const type of blocked) addEventListener(type, block, true);
    addEventListener('pagehide', cancel, true);
    addEventListener('pointermove', move, true);
    addEventListener('click', click, true);
    addEventListener('keydown', key, true);
});
