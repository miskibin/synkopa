(() => {
  const rail = document.getElementById('devices');
  const nav = document.getElementById('device-nav');
  const [previous, next] = nav.querySelectorAll('button');

  function updateNav() {
    previous.disabled = rail.scrollLeft < 2;
    next.disabled = rail.scrollWidth - rail.clientWidth - rail.scrollLeft < 2;
  }
  function advance(direction) {
    const start = rail.getBoundingClientRect().left;
    const offsets = Array.from(rail.children, card => card.getBoundingClientRect().left - start);
    const delta = direction > 0 ? offsets.find(x => x > 2) : offsets.reverse().find(x => x < -2);
    if (delta !== undefined) rail.scrollBy({ left: delta, behavior: 'instant' });
    updateNav();
  }
  previous.addEventListener('click', () => advance(-1));
  next.addEventListener('click', () => advance(1));
  rail.addEventListener('scroll', updateNav, { passive: true });
  window.addEventListener('resize', updateNav);
  nav.hidden = false;
  updateNav();

  for (const demo of document.querySelectorAll('.edit-demo')) {
    const audio = demo.querySelector('audio');
    const links = demo.querySelectorAll('.auditions a');
    const status = demo.querySelector('[role=status]');
    const name = demo.querySelector('h3').textContent;
    audio.addEventListener('error', () => { status.textContent = 'This recording could not be loaded.'; });
    for (const link of links) {
      link.addEventListener('click', event => {
        if (event.ctrlKey || event.metaKey || event.shiftKey || event.altKey || event.button !== 0) return;
        event.preventDefault();
        for (const other of links) other.removeAttribute('aria-current');
        link.setAttribute('aria-current', 'true');
        audio.setAttribute('aria-label', name + ', ' + link.textContent);
        status.textContent = '';
        audio.src = link.href;
        audio.play().catch(error => {
          if (audio.src === link.href && error.name !== 'AbortError') status.textContent = 'Could not play this recording. Try the audio controls.';
        });
      });
    }
  }
})();
