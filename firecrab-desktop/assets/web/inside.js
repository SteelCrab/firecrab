import { meter } from './meter.js'
import { controlWidth } from './edit.js'
import { kernelFoot } from './kernels.js'
import { act, attr, button, closeMenu, element, mark, move, newSandbox, rows, state, text, visible,
  words } from './app.js'
import { busy, cancelCheck, checkingPackages, events, hear, info, issue, panel, size, t, task, unavailable } from './guest-actions.js'
import { appError, programs, where } from './guest-apps.js'
import { podbagMark } from './icons.js'
import { aboutPodbag, enginePanel, podbag } from './guest-containers.js'
import { addContainer, clearPasswords, picker } from './guest-draft.js'

const tabs = {
  containers: {
    containers: 'sidebar.containers', images: 'group.image.name', volumes: 'group.volume.name',
    networks: 'group.network.name', projects: 'containers.projects', engine: 'containers.engine',
  },
  apps: { installed: 'apps.installed', running: 'state.running', updates: 'apps.updates', add: 'apps.add' },
}

function source(tab) {
  return ['installed', 'running', 'add'].includes(tab) ? 'apps' : tab
}

export function count(id, tab) {
  const view = state?.inside?.vms[id]?.[source(tab)]
  if (view?.state !== 'known' || tab === 'add') return
  if (tab === 'running') return view.rows.filter(row => row.runs).length
  if (tab === 'engine') return 1
  return view.rows.length
}

function total(vms, tab) {
  const counts = vms.map(vm => count(vm.id, tab)).filter(n => n != null)
  return counts.length ? String(counts.reduce((sum, n) => sum + n, 0)) : ''
}

function heading(vm, data, apps) {
  const items = apps ? data?.apps?.rows : data?.containers?.rows
  if (!items?.length) return ''
  if (apps) {
    if (items.some(app => app.bytes == null)) return ''
    return size(items.reduce((sum, app) => sum + app.bytes, 0))
  }
  if (!items.some(item => item.cpu != null)) return ''
  const cpu = items.reduce((sum, item) => sum + (item.cpu ?? 0), 0) / 100
  const memory = items.reduce((sum, item) => sum + (item.memory ?? 0), 0)
  return t('field.cpu') + ' ' + cpu.toLocaleString(words.lang) + ' % · ' + words.MEMORY + ' ' +
    size(memory) + ' / ' + vm.facts[2][1]
}

function sandboxGroup(id, context) {
  const name = element('bdi')
  const linux = element('span')
  const use = element('span', 'guest-use')
  const all = button(t('apps.update_all'), () => {
    if (checkingPackages(busy(id, 'app:@packages'))) return cancelCheck()
    task(id, { kind: 'upgrade' })
  }, 'button')
  const brand = podbagMark(18)
  const about = context.manage && context.tab === 'containers' ? aboutPodbag() : null
  const label = element('div', 'guest-group', name, brand, linux, ...(about ? [about.question] : []), use, all)
  label.tabIndex = -1
  const asleep = element('p', 'guest-muted')
  const message = element('p', 'guest-muted guest-install-status')
  attr(message, 'role', 'status')
  const bar = meter()
  const body = element('div')
  const node = element('section', 'guest-sandbox list-rows', label)
  if (about) node.append(about.film, about.legend)
  const prompt = kernelFoot()
  node.append(asleep, message, bar, prompt, body)
  node.update = vm => {
    const data = state.inside?.vms[id]
    const { tab, apps } = context
    const view = data?.[source(tab)]
    visible(all, tab === 'updates' && view?.state === 'known' && view.rows.length)
    const check = busy(id, 'app:@packages')
    text(all, checkingPackages(check) ? t('word.cancel') : t('apps.update_all'))
    all.disabled = Boolean(check && !checkingPackages(check))
    const progress = apps || tab === 'images' ? data?.installing : null
    bar.update(progress)
    const note = progress?.text || (apps ? data?.activity
      : data?.skipped ? t('guest.podbag_skipped', { count: data.skipped }) : null)
    visible(message, note)
    text(message, note ?? '')
    visible(asleep, view?.asleep)
    text(asleep, view?.asleep ? view.text : '')
    // The normal engine row already names its sandbox.
    visible(label, context.manage && (tab !== 'engine' || view?.state !== 'known' || !!vm.kernel?.foot))
    mark(label, vm, 15)
    info(name, vm.shortName)
    name.title = vm.name
    const version = !apps && (data?.engine?.rows?.version || view?.version)
    brand.toggleAttribute('hidden', !version && !about)
    if (about) info(linux, version ? t('containers.service', { version }) : 'Podbag')
    else info(linux, apps ? vm.facts[0][1] : version || '')
    info(use, apps ? heading(vm, data, apps) : '')
    const question = !apps && vm.kernel?.foot
    visible(body, !(question?.meter || question?.accept))
    prompt.update(question, id, label)
    if (body.hidden) return
    if (!context.manage && vm.progress) {
      body.replaceChildren(element('p', 'guest-progress', [vm.progress, vm.step].filter(Boolean).join(' · ')))
      return
    }
    if (apps && note && view?.state === 'reading') {
      body.replaceChildren()
      return
    }
    if (!apps && view?.action === 'prepare') {
      if (about) {
        const note = panel(body, 'missing', () => element('p', 'guest-muted'))
        text(note, busy(id, '@engine')?.text || view.text)
      } else panel(body, 'prepare', () => enginePanel(id, context)).update(view)
      return
    }
    if (view?.state !== 'known') {
      const status = JSON.stringify([view, vm.kernel?.containers, vm.kernel?.containerPending, vm.can.start, busy(id, '@engine')?.text, busy(id, 'app:@packages')?.text])
      panel(body, status, () => unavailable(vm, view))
      return
    }
    const content = panel(body, tab, () => apps ? programs(id, tab, context) : podbag(id, tab, context))
    content.update(vm, data)
  }
  return node
}

function noticesFor(id) {
  const notices = element('div')
  notices.update = ({ vm, messages, apps }) => {
    rows(notices, messages, e => e.id + '/' + (vm.kernel?.containerPending || !!vm.kernel?.containers), () => {
      const line = element('div')
      line.update = entry => {
        if (line.firstChild) return
        if (entry.type === 'notice' || entry.notice) {
          const notice = issue(id, entry.notice ? { ...entry, text: entry.notice } : entry)
          attr(notice, 'role', 'status')
          notice.classList.add('guest-muted')
          line.append(notice)
        } else if (apps) line.append(appError(id, entry))
        else if (entry.action) {
          const help = unavailable(vm, entry)
          const error = issue(vm.id, entry)
          help.append(error.lastChild)
          line.append(help)
        } else line.append(issue(id, entry))
      }
      return line
    })
  }
  return notices
}

function offRow(id) {
  const name = element('bdi')
  const linux = element('span')
  const start = button(words.TURN_ON, (_, control) => act('start', { vm: id }, control), 'button')
  const node = element('div', 'guest-off-row', name, linux, start)
  node.update = vm => {
    mark(node, vm, 15)
    info(name, vm.shortName)
    name.title = vm.name
    info(linux, vm.facts[0][1])
    start.disabled = !vm.can.start
  }
  return node
}

export function offGroup() {
  const count = element('small')
  const list = element('div')
  const toggle = button(t('manage.off'), () => {
    list.hidden = !list.hidden
    attr(toggle, 'aria-expanded', !list.hidden)
  })
  toggle.append(count)
  const node = element('section', 'guest-off', toggle, list)
  let alone
  node.update = (vms, all) => {
    if (all !== alone || node.hidden) list.hidden = !all
    alone = all
    visible(node, vms.length)
    text(count, String(vms.length))
    attr(toggle, 'aria-expanded', !list.hidden)
    rows(list, vms, vm => vm.id, offRow)
  }
  return node
}

function canAddContainer(vm) {
  return vm.on && !state.inside?.vms[vm.id]?.needsUpdate
}

function management(page, config, context, draw) {
  const apps = page === 'apps'
  const title = element('h1', '', t('sidebar.' + page))
  const filter = picker([], true)
  const head = element('header', 'guest-head', title, filter)
  const add = apps ? null : button(t('containers.add'), key => context.add(key), 'button strong')
  if (add) head.append(add)
  const choices = element('div', 'guest-tabs')
  attr(choices, 'role', 'tablist')
  attr(choices, 'aria-label', title.textContent)
  const buttons = Object.entries(tabs[page]).map(([tab, label]) => {
    const option = button(t(label), () => context.switch(tab))
    option.append(element('small', tab !== 'add' ? 'count' : ''))
    option.tab = tab
    attr(option, 'role', 'tab')
    attr(option, 'aria-controls', 'guest-list')
    choices.append(option)
    return option
  })
  choices.addEventListener('keydown', event => {
    const rtl = choices.matches(':dir(rtl)')
    const next = move(event, buttons, rtl ? 'ArrowRight' : 'ArrowLeft', rtl ? 'ArrowLeft' : 'ArrowRight')
    if (!next) return
    next.focus()
    context.switch(next.tab)
  })
  filter.addEventListener('change', () => {
    config.vm = filter.value || null
    draw()
  })
  if (apps) title.title = where()
  const node = element('div', 'guest-management', head, choices,
    context.scene(apps ? 'app' : 'container', head))
  node.update = (vms, selected) => {
    filter.update(vms)
    filter.value = config.vm || ''
    visible(filter, vms.length > 1)
    if (add) add.disabled = !selected.some(canAddContainer)
    for (const button of buttons) {
      const active = context.tab === button.tab
      attr(button, 'aria-selected', active)
      button.tabIndex = active ? 0 : -1
      text(button.lastChild, total(selected, button.tab))
    }
  }
  return node
}

export function inside({ scene, look, section, manage, signal }) {
  const filters = {
    containers: { tab: 'containers', vm: null },
    apps: { tab: 'installed', vm: null },
  }
  const empty = element('div', 'guest-empty')
  const head = element('div')
  const list = element('div')
  list.id = 'guest-list'
  const off = offGroup()
  const alerts = element('div', 'guest-notices')
  const node = element('div', 'inside', head, empty, list, off, alerts)
  node.style.setProperty('--control', controlWidth([
    'word.open', 'word.copy', 'power.on', 'containers.log', 'guest.install', 'command.update.name',
  ], 24))
  let page, sandbox, tab, selection, detail, place
  const places = new Map()
  window.addEventListener('scroll', () => {
    if (place) place.scroll = window.scrollY
  }, { signal })
  const context = {
    scene,
    get manage() { return page !== 'sandbox' },
    get tab() { return page === 'sandbox' ? tab : filters[page].tab },
    get apps() { return page === 'apps' || tab === 'apps' },
    detail: () => detail,
    chosen: (id, item) => selection?.vm === id && selection.id === item.id && selection.name === item.name,
    select(vm, item, view = 'log') {
      selection = { vm, id: item.id, name: item.name }
      detail = view
      draw(true)
    },
    // The sandbox shows only its own apps; adding more happens in the management page.
    addApps(id) {
      Object.assign(filters.apps, { tab: 'add', vm: id })
      manage('apps')
    },
    engine(id, tab) {
      Object.assign(filters.containers, { vm: id, tab })
      manage('containers')
    },
    switch(next) {
      closeMenu()
      filters[page].tab = next
      draw()
      const active = head.querySelector('[aria-selected=true]')
      if (active) {
        const box = active.getBoundingClientRect()
        const area = active.parentElement.getBoundingClientRect()
        if (box.left < area.left || box.right > area.right) active.scrollIntoView({ block: 'nearest' })
      }
    },
    add(key, id, image) {
      const vms = shown().filter(vm => canAddContainer(vm) && (!id || vm.id === id))
      addContainer(key, vms, vm => {
        if (page === 'containers') context.switch('containers')
        else if (page === 'sandbox' && vm === sandbox && tab !== 'containers') section(vm, 'containers')
        else if (page) draw()
      }, image)
    },
  }

  function shown() {
    const id = context.manage ? filters[page].vm : sandbox
    return (state.vms ?? []).filter(vm => !id || vm.id === id)
  }

  function watch(selected, force) {
    const visit = { page, vm: context.manage ? filters[page].vm : sandbox, tab: context.tab }
    if (context.tab !== 'containers') place = null
    else {
      const key = visit.vm ?? null
      if (!places.has(key)) places.set(key, { scroll: 0 })
      const saved = places.get(key)
      if (saved !== place) {
        place = saved
        selection = saved.selection
        detail = saved.detail
        const scroll = saved.scroll
        requestAnimationFrame(() => {
          if (place !== saved || signal?.aborted) return
          window.scrollTo(0, scroll)
          saved.scroll = scroll
        })
      }
      const items = vm => state.inside?.vms[vm.id]?.containers.rows ?? []
      const reading = selection && selected.some(vm => vm.id === selection.vm &&
        state.inside?.vms[vm.id]?.containers.state !== 'known')
      if (!reading && !selected.some(vm => items(vm).some(item => context.chosen(vm.id, item)))) {
        selection = null
        detail = 'log'
        for (const vm of selected) {
          const first = items(vm).find(item => item.name && item.state === 'running')
          if (!first) continue
          selection = { vm: vm.id, id: first.id, name: first.name }
          break
        }
      }
      Object.assign(saved, { selection, detail })
      if (selection?.name && detail === 'log') {
        visit.logVm = selection.vm
        visit.container = selection.name
      }
    }
    look(visit, force)
  }

  function draw(force = false) {
    if (!page) return
    const vms = state.vms ?? []
    if (context.manage && !vms.some(vm => vm.id === filters[page].vm)) filters[page].vm = null
    const selected = shown()
    watch(selected, force === true)
    node.classList.toggle('managing', context.manage)
    if (context.manage) {
      panel(head, page, () => management(page, filters[page], context, draw)).update(vms, selected)
    } else head.replaceChildren()
    if (!selected.length && !empty.firstChild) {
      empty.append(element('p', '', t('containers.none')), button(words.NEW,
        key => newSandbox(key), 'button strong'))
    }
    visible(empty, !selected.length)
    if (list.section !== context.tab) {
      list.section = context.tab
      list.replaceChildren()
    }
    attr(list, 'role', context.manage ? 'tabpanel' : 'region')
    const group = context.manage && !filters[page].vm
    const asleep = vm => vm.off && (context.apps || !(vm.kernel?.foot?.accept || vm.kernel?.foot?.meter))
    const stopped = group ? selected.filter(asleep) : []
    const active = group ? selected.filter(vm => !asleep(vm)) : selected
    rows(list, active, vm => vm.id, id => sandboxGroup(id, context))
    // Use the failures the current view actually drew. Filtered, asleep
    // and unavailable rows can still report an error at the foot.
    const reported = new Set(Array.from(list.querySelectorAll('.row-failed:not([hidden])'), row => row.issueId))
    const notes = active.map(vm => ({
      vm, apps: context.apps,
      messages: events(vm.id).filter(e => e.type === 'failed' ? !reported.has(e.id) : e.type === 'notice' || e.notice),
    })).filter(group => group.messages.length)
    rows(alerts, notes, group => group.vm.id, noticesFor)
    off.update(stopped, !active.length)
  }

  function show(next, id, section) {
    clearPasswords()
    if (page !== next || sandbox !== id) {
      place = null
      list.replaceChildren()
    }
    page = next
    sandbox = id
    tab = section
    draw()
    hear()
  }

  function hide() {
    clearPasswords()
    if (page) {
      page = place = null
      head.replaceChildren()
      list.replaceChildren()
      look({})
    }
    hear()
  }
  return { node, show, hide }
}
