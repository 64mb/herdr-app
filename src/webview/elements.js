async (action, selector, index, value) => {
    const visible = el => {
        if (!el.getClientRects().length || el.closest('[hidden],[inert]')) return false;
        if (el.checkVisibility) return el.checkVisibility({opacityProperty:true, visibilityProperty:true});
        const style = getComputedStyle(el);
        return style.visibility === 'visible' && style.opacity !== '0';
    };
    const disabled = el => el.matches(':disabled') || !!el.closest('[aria-disabled="true"]');
    if (action === 'web.snapshot') {
        const nodes = [...document.querySelectorAll('a,button,input,textarea,select,[role],[contenteditable]')].filter(visible);
        const text = document.body?.innerText || '';
        return {result:{
            text:text.slice(0, 100000), truncated:nodes.length > 500 || text.length > 100000,
            elements:nodes.slice(0, 500).map(e => ({
                tag:e.localName, id:e.id, name:e.getAttribute('name'), role:e.getAttribute('role'),
                type:e.getAttribute('type'), disabled:disabled(e),
                checked:e.matches('input[type=checkbox],input[type=radio]') ? e.checked : undefined,
                label:(e.getAttribute('aria-label') || e.labels?.[0]?.innerText || e.innerText || e.placeholder || '').slice(0,256)
            }))
        }};
    }
    let nodes;
    try { nodes = [...document.querySelectorAll(selector)]; }
    catch { return {error:'invalid CSS selector'}; }
    if (!nodes.length) return {error:'element not found'};
    const matches = nodes.filter(visible);
    if (!matches.length) return {error:'element is hidden'};
    if (index === null && matches.length !== 1) return {error:'ambiguous selector: ' + matches.length + ' visible matches; specify index'};
    const e = matches[index ?? 0];
    if (!e) return {error:'visible element index out of range'};
    if (disabled(e)) return {error:'disabled element'};
    if (action === 'web.click') {
        if (typeof e.click !== 'function') return {error:'target does not support click'};
        e.click();
        return {result:true};
    }
    if (action === 'web.check') {
        if (!e.matches('input[type=checkbox],input[type=radio]')) return {error:'expected checkbox or radio'};
        if (e.type === 'radio' && !value) return {error:'select a different radio instead'};
        if (e.checked !== value) e.click();
        await Promise.resolve();
        return e.checked === value ? {result:true} : {error:'checked state did not change'};
    }
    if (!e.matches('input,textarea') || e.readOnly) return {error:'field is not editable'};
    if (e.matches('input') && !/^(text|search|email|number|tel|url|password|time|date|datetime-local|month|week)$/.test(e.type))
        return {error:'unsupported field type: ' + e.type};
    const probe = e.cloneNode(false);
    probe.value = value;
    if (probe.value !== value) return {error:'value rejected by field type'};
    e.focus();
    const prototype = e.localName === 'input' ? HTMLInputElement.prototype : HTMLTextAreaElement.prototype;
    Object.getOwnPropertyDescriptor(prototype, 'value').set.call(e, value);
    for (const type of ['input','change']) e.dispatchEvent(new Event(type, {bubbles:true, composed:true}));
    await Promise.resolve();
    return e.isConnected && e.value === value ? {result:true} : {error:'field did not retain value'};
}
