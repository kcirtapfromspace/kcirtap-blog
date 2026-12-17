// Keep real links for new tabs, copied URLs and browsers without scripts.
for (const link of document.querySelectorAll('.home .posts > li > a')) {
    link.setAttribute('aria-expanded', 'false');
    link.addEventListener('click', async event => {
        if (event.button || event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
        event.preventDefault();

        const row = link.parentElement;
        const open = link.getAttribute('aria-expanded') === 'true';
        link.setAttribute('aria-expanded', String(!open));
        if (open) {
            // Return to the title when closing from deep inside a post.
            if (row.getBoundingClientRect().top < 0) {
                row.scrollIntoView({ behavior: 'instant' });
            }
            link.nextElementSibling.hidden = true;
            return;
        }
        if (link.nextElementSibling) {
            link.nextElementSibling.hidden = false;
            return;
        }

        const reader = document.createElement('article');
        reader.className = 'reader';
        reader.textContent = 'Loading…';
        link.after(reader);
        try {
            const response = await fetch(link.href);
            if (!response.ok) throw new Error(response.status);
            const page = new DOMParser().parseFromString(await response.text(), 'text/html');
            const content = page.querySelector('.post-content');
            if (!content) throw new Error('Custom article layout');
            for (const el of content.querySelectorAll('[href], [src]')) {
                for (const attr of ['href', 'src']) {
                    if (el.hasAttribute(attr)) el.setAttribute(attr, new URL(el.getAttribute(attr), response.url));
                }
            }
            const permalink = document.createElement('a');
            permalink.href = link.href;
            permalink.textContent = 'permalink ↗';
            reader.replaceChildren(permalink, content);
            reader.dispatchEvent(new Event('post-loaded', { bubbles: true }));
        } catch {
            if (!reader.hidden) location.assign(link.href);
            reader.remove();
        }
    });
}
