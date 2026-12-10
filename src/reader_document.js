(() => {
    // WebKit takes its media preference from the desktop. Resolve only colour
    // scheme conditions, leaving responsive layouts and sender colours intact.
    const lightMedia = media => media.replace(
        /\(\s*prefers-color-scheme\s*:\s*(dark|light)\s*\)/gi,
        (_, scheme) => scheme.toLowerCase() === 'light' ? '(width >= 0px)' : '(width < 0px)'
    );

    for (const element of document.querySelectorAll('style[media], source[media], link[media]')) {
        const media = lightMedia(element.media);
        if (element.media !== media) element.media = media;
    }
    function resolveRules(rules) {
        for (const rule of rules) {
            if (rule instanceof CSSMediaRule) {
                const media = lightMedia(rule.media.mediaText);
                if (rule.media.mediaText !== media) rule.media.mediaText = media;
            }
            if (rule.cssRules) resolveRules(rule.cssRules);
        }
    }
    for (const sheet of document.styleSheets) {
        if (sheet.ownerNode?.localName === 'style') resolveRules(sheet.cssRules);
    }

    const notify = () => window.webkit.messageHandlers.postbirdLayout.postMessage(null);
    notify();
    window.addEventListener('load', notify, true);
    document.fonts.ready.then(notify);
})();
