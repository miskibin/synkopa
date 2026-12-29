// Published daily by release-stats.yml; no widget, credentials or per-visitor API quota.
const snapshot = 'https://raw.githubusercontent.com/miskibin/synkopa/stats/repo.csv'

export async function showRepoStars(link) {
  try {
    const response = await fetch(snapshot, { credentials: 'omit', referrerPolicy: 'no-referrer' })
    if (!response.ok) return
    const row = (await response.text()).trim().split(/\r?\n/).pop()
    const match = /^(\d{4}-\d{2}-\d{2}),(\d+),\d+$/.exec(row)
    if (!match) return
    const count = Number(match[2])
    if (!Number.isSafeInteger(count)) return
    const label = count.toLocaleString('en-US')
    const badge = link.querySelector('.star-count')
    badge.textContent = count < 10000 ? label : Intl.NumberFormat('en', {notation: 'compact'}).format(count)
    link.title = `Star Synkopa on GitHub - ${label} stars as of ${match[1]}`
    link.setAttribute('aria-label', link.title)
    badge.hidden = false
  } catch {
    // When the snapshot is unavailable the ordinary Star link still works.
  }
}
