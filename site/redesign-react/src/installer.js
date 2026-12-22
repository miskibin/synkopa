// The visitor's desktop system and the installer that suits it. Phones and unknown
// systems get the releases page, which lists every download.
export const platform = (() => {
  const ua = navigator.userAgent,
    p = navigator.userAgentData?.platform || navigator.platform || ''
  if (/android|iphone|ipad|ipod/i.test(ua) || navigator.userAgentData?.mobile)
    return null
  if (/^win/i.test(p) || /windows/i.test(ua))
    return { name: 'Windows', suffix: '_x64-setup.exe' }
  if (/^mac/i.test(p) || /mac os x/i.test(ua))
    return { name: 'macOS', suffix: '_aarch64.dmg' }
  if (/linux/i.test(p) || /linux/i.test(ua)) return { name: 'Linux' }
  return null
})()
let installerReq
export async function installer() {
  if (!platform?.suffix) return null
  installerReq ??= fetch(
    'https://api.github.com/repos/miskibin/synkopa/releases/latest',
  )
    .then((r) => (r.ok ? r.json() : null))
    .then(
      (j) =>
        j?.assets?.find(
          (a) =>
            a.state === 'uploaded' &&
            !a.name.startsWith('updater-') &&
            a.name.endsWith(platform.suffix),
        )?.browser_download_url ?? null,
    )
    .catch(() => null)
  return installerReq
}
