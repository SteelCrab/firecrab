import { act, attr, element, enabled, foldFilm, mark, menuButton, rows, seenFilm, state, text, visible, words } from './app.js'
import { kernelButton, kernelFoot } from './kernels.js'
import { Film } from './scene.js'
import { playButton } from './scenes.js'

function user() {
  const icon = element('span')
  const name = element('bdi')
  const item = element('span', 'kernel-user', icon, name)
  item.update = member => {
    const vm = state.vms?.find(v => v.id === member.id)
    if (vm) mark(icon, { logo: vm.logo, on: true }, 16)
    visible(icon, !!vm)
    text(name, (member.next ? '→ ' : '') + member.name)
    name.title = member.name
  }
  return item
}

function row() {
  let version
  const name = element('strong')
  const newest = element('span', 'kernel-newest', words.text['kernels.newest'])
  const status = element('span', 'kernel-hint')
  const members = element('div', 'kernel-users')
  const size = element('span', 'kernel-size')
  const update = kernelButton(words.text['ai.update'], () => ({ kind:'group', version }))
  const menu = menuButton(false, () => [
    { id:'delete', label:words.DELETE + '…', disabled:!menu.unused,
      run:() => act('kernel', { task:{ kind:'remove', version } }) },
  ])
  menu.classList.add('row-end')
  const line = element('div', 'kernel-line', name, newest, element('div', '', status, members), size, update, menu)
  line.update = item => {
    version = item.version
    text(name, version)
    name.dir = item.distribution ? 'auto' : 'ltr'
    line.classList.toggle('distro', item.distribution)
    text(size, item.size)
    text(status, item.status)
    visible(status, !!item.status)
    visible(newest, item.newest)
    rows(members, item.users, member => member.id, user)
    visible(update, item.update)
    enabled(update, item.update)
    visible(menu, !item.distribution && state.kernels.auto != null)
    menu.unused = item.remove
    attr(menu.firstChild, 'aria-label', words.text['word.more_for'].replace('{item}', version))
  }
  return line
}

export function kernelPage() {
  const w = words.text
  const head = element('div', 'image-pair', element('h1', '', w['kernels.title']))
  const trigger = playButton(head)
  const all = kernelButton('', () => ({ kind:'group', version:null }), 'button strong')
  head.append(all)
  const film = element('div', 'ai-scene')
  const { scenes, labels } = words.films
  const stop = scenes.kernel && Film.card(film, [scenes.kernel], labels, {
    open: state.open_films.includes('scene.kernel') || (state.films && !state.seen_films.includes('scene.kernel') && !state.folded_films.includes('scene.kernel')),
    trigger, fold:foldFilm, seen:seenFilm,
  })
  const about = element('p', '', w['kernels.about'])
  const prompt = kernelFoot()
  const notice = element('p', 'kernel-notice')
  const list = element('div')
  const toggle = kernelButton('', () => ({ kind:'auto', on:!state.kernels.auto }), 'row-switch')
  attr(toggle, 'role', 'switch')
  attr(toggle, 'aria-label', w['kernels.auto'])
  const automatic = element('div', 'image-pair kernel-auto', element('span', '', w['kernels.auto']), toggle)
  const used = element('span')
  const clean = kernelButton('', () => ({ kind:'remove', version:null }), 'kernel-clean')
  const footer = element('footer', 'image-pair', used, clean)
  const node = element('section', 'list-rows', head, film, about, prompt, notice, list, automatic, footer)
  function update() {
    const data = state.kernels
    if (!data) return
    text(all, w[data.current ? 'kernels.current' : 'kernels.all'])
    visible(all, data.auto != null && data.rows.length)
    enabled(all, data.canUpdate)
    visible(about, !data.foot)
    prompt.update(data.foot)
    visible(notice, !!data.notice)
    text(notice, data.notice ?? '')
    rows(list, data.rows, item => item.version, row)
    visible(automatic, data.auto != null)
    attr(toggle, 'aria-checked', !!data.auto)
    enabled(toggle, data.editable)
    visible(footer, data.rows.length)
    text(used, data.used)
    visible(clean, !!data.clean && data.auto != null)
    text(clean, data.clean ?? '')
    enabled(clean, data.editable)
  }
  return { node, update, dispose:() => stop?.() }
}
