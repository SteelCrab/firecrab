import { meter as downloadMeter } from './meter.js'
import { attr, button, element, failure, iconButton, menuButton, request, state, svg, words } from './app.js'
import { scene } from './scenes.js'
import { demonstration } from './film.js'
import { Film } from './scene.js'

function send(action) {
  request('nav', { page: 'updater', action }).catch(() => failure(words.changed))
}

function updateStatus(work) {
  if (!work) return state.updateStatus
  return state.updates.step == null ? work : [state.updateStatus, work].join(' · ')
}

function meter() {
  const bar = downloadMeter()
  bar.update({ text: state.updateStatus, fraction: state.updateProgress })
  return bar
}

export function updateCard(open) {
  const card = element('div', 'update-card')
  let last
  card.refresh = () => {
    const u = state.updates, t = words.text
    card.hidden = !state.updateCard
    if (card.hidden) return
    const busy = u.waiting || u.step != null
    const heading = u.latest || u.current
    const status = updateStatus(busy && state.updateWork)
    const key = [heading, u.manual, busy, status, state.updateProgress, words.lang].join()
    if (last === key) return
    last = key
    const row = element('div', '', button(heading, open))
    if (!busy) row.append(iconButton('close', t['update.later'], () => send('later')))
    const label = busy ? status : t[u.manual ? 'update.look' : 'command.update.name']
    const action = button(label, open, busy ? 'update-status' : 'button')
    card.replaceChildren(row, action)
    if (u.step != null) card.append(meter())
  }
  return card
}

function newer(version, current) {
  const old = current.split('.').map(Number)
  for (const [i, part] of version.split('.').map(Number).entries()) {
    if (old[i] !== part) return part > old[i]
  }
  return false
}

// Keep a single clock. Inactive films, including every film in reduced motion,
// show the final picture without a timer.
function play(items) {
  const events = new AbortController(), signal = events.signal
  const calm = matchMedia('(prefers-reduced-motion: reduce)')
  let chosen, frame, last
  function draw(item, time) {
    Film.draw(item.canvas, item.film.scene, time, item.film.words)
  }
  function tick(now) {
    if (last && now - last < 500) chosen.time = (chosen.time + (now - last) / 1000) % chosen.film.scene.length
    last = now
    draw(chosen, chosen.time)
    frame = requestAnimationFrame(tick)
  }
  function choose() {
    cancelAnimationFrame(frame)
    last = undefined
    let next, d = Infinity
    for (const item of items) {
      const r = item.node.getBoundingClientRect()
      const to = Math.abs((r.top + r.bottom - innerHeight) / 2)
      if (!document.hidden && !calm.matches && r.bottom > 0 && r.top < innerHeight && to < d) {
        next = item
        d = to
      }
    }
    if (chosen && next !== chosen) draw(chosen, chosen.film.scene.length)
    chosen = next
    if (next && !next.paused) frame = requestAnimationFrame(tick)
    else if (next) draw(next, next.time)
  }
  const sizes = new ResizeObserver(() => {
    for (const item of items) draw(item, item.film.scene.length)
    choose()
  })
  for (const item of items) {
    sizes.observe(item.node)
    item.node.addEventListener('click', () => {
      item.paused = !item.paused
      attr(item.node, 'aria-label', words.text[item.paused ? 'film.play' : 'film.pause'])
      choose()
    }, { signal })
  }
  window.addEventListener('scroll', choose, { signal, passive: true })
  document.addEventListener('visibilitychange', choose, { signal })
  calm.addEventListener('change', choose, { signal })
  return () => { events.abort(); sizes.disconnect(); cancelAnimationFrame(frame) }
}

let edition, back
class UpdatePage extends HTMLElement {
  connectedCallback() {
    const t = words.text
    this.last = null
    this.head = element('section', 'update-head')
    this.tablist = element('div', 'update-tabs')
    attr(this.tablist, 'role', 'tablist')
    this.features = element('section', 'features')
    this.help = element('section', 'update-help')
    this.help.hidden = true
    this.menu = menuButton(false, () => {
      const u = state.updates
      return [
        { id: 'check', label: t['update.again'], disabled: u.waiting || u.step != null,
          run: () => request('nav', { page: 'checkUpdate' }).catch(() => failure(words.changed)) },
        { id: 'auto', label: t['update.automatic'], checked: u.automatic,
          run: () => send(u.automatic ? 'off' : 'on') },
        { id: 'notes', label: t['update.other'], separate: true, disabled: !this.notes,
          checked: !!this.notes && !this.notes.hidden, run: () => {
            if (!this.notes) return
            this.toggleHelp(false)
            this.notes.hidden = !this.notes.hidden
          } },
        { id: 'help', label: t['update.how'], checked: !this.help.hidden,
          run: () => this.toggleHelp(this.help.hidden) },
      ]
    })
    this.row = element('div', 'update-row')
    this.head.append(this.row, this.menu)
    this.messages = element('div', 'update-messages')
    this.replaceChildren(this.head, this.messages, this.help, this.tablist, this.features)
    this.refresh()
  }
  toggleHelp(open) {
    if (open === !this.help.hidden) return
    this.help.hidden = !open
    if (open) {
      if (this.notes) this.notes.hidden = true
      const title = element('header', 'film-title', element('h3', '', words.text['update.how']))
      const guide = scene('update', title)
      this.usage = demonstration('update', title)
      this.help.append(title, guide, this.usage.node)
    } else {
      this.usage?.dispose()
      this.usage = null
      this.help.replaceChildren()
    }
  }
  disconnectedCallback() {
    this.stop?.()
    this.usage?.dispose()
    this.rev = null
  }
  refresh() {
    const u = state.updates, t = words.text, panel = state.updatePanel
    if (!u) return
    const busy = u.waiting || u.step != null
    const rev = [u.revision, u.current, busy, u.download, state.lang].join()
    if (rev !== this.rev) {
      this.rev = rev
      request('nav', { page: 'updates' }).then(list => {
        if (rev !== this.rev) return
        const keepNotes = this.notes && !this.notes.hidden
        if (this.list?.[0]?.version !== list[0]?.version && this.list?.length) edition = null
        this.list = list
        this.show(Math.max(0, list.findIndex(e => e.version === edition)))
        if (keepNotes && this.notes) this.notes.hidden = false
        if (back != null) {
          window.scrollTo(0, back)
          back = null
        }
      }).catch(() => { this.rev = null })
    }
    const key = JSON.stringify([u, state.updateWork, panel.title, state.updateTitle, state.updateStatus])
    if (this.last === key) return
    this.last = key
    const heading = element('h1', '', state.updateTitle)
    heading.title = 'firecrab update'
    heading.dir = 'ltr'
    const work = u.latest && state.updateWork
    const status = element('span', work ? 'update-status warning' : 'update-status', updateStatus(work))
    attr(status, 'aria-live', 'polite')
    const info = element('div', 'update-info', heading, status)
    const row = this.row
    row.replaceChildren(info)
    this.messages.replaceChildren()
    if (u.waiting || u.step === 0 || u.step === 1) {
      row.append(button(t['word.cancel'], () => send('cancel'), 'button quiet'))
    }
    const checking = u.automatic && panel.title === t['update.checking']
    if ((state.updateProblem || checking) && !u.done && !busy) {
      this.messages.append(element('p', checking ? '' : 'problem', panel.title))
    }
    if (u.failure) this.messages.append(element('p', 'problem', u.failure))
    if (u.command || u.manualCommand) this.messages.append(element('p', '', [t['update.hand'], u.manualCommand].filter(Boolean).join(' ')))
    if (u.inApp && u.step == null) this.messages.append(element('p', '', t['update.in_app']))
    if (u.latest && !busy) {
      if (!u.download && work) row.append(button(t['update.wait'], () => send('wait'), 'button quiet'))
      const update = button(state.updateAction, () => {
        if (u.download) window.open('https://github.com/SteelCrab/firecrab/releases/latest', '_blank', 'noopener')
        else send('install')
      }, 'button strong')
      if (!u.download && state.updateReplacesApp) {
        update.title = t['update.notice']
        attr(update, 'aria-description', update.title)
      }
      row.append(update)
    }
    if (u.step != null) row.append(meter())
  }
  show(index) {
    this.stop?.()
    const item = this.list[index], u = state.updates, t = words.text
    this.features.replaceChildren()
    this.notes = null
    this.tablist.replaceChildren()
    if (!item) return
    edition = item.version
    for (const [i, entry] of this.list.entries()) {
      const select = n => {
        this.show((n + this.list.length) % this.list.length)
        this.tablist.querySelector('[aria-selected=true]').focus({ preventScroll: true })
      }
      const tab = button(entry.version, () => select(i))
      tab.tabIndex = index === i ? 0 : -1
      attr(tab, 'role', 'tab')
      attr(tab, 'aria-selected', index === i)
      if (newer(entry.version, u.current)) tab.append(element('span', 'edition-dot'))
      tab.onkeydown = e => {
        if (!['ArrowRight', 'ArrowLeft'].includes(e.key)) return
        e.preventDefault()
        select(i + (e.key === 'ArrowRight' ? 1 : -1))
      }
      this.tablist.append(tab)
    }
    const films = [], upcoming = newer(item.version, u.current)
    const show = (parent, feature) => {
      const title = element('h3', '', feature.title)
      if (feature.sentence) {
        title.title = feature.sentence
        attr(title, 'aria-description', feature.sentence)
      }
      const row = element('div', 'update-row', title)
      const place = feature.place
      if (place && !upcoming && !u.waiting && u.step == null) {
        row.append(button(t['update.go'], () => {
          back = scrollY
          this.go(place)
        }, 'button quiet'))
      }
      parent.append(row)
      if (feature.film) {
        const canvas = svg('svg', { viewBox: '0 0 600 290', 'aria-hidden': true })
        const node = element('button', 'film film-card', canvas)
        attr(node, 'aria-label', t['film.pause'])
        parent.append(node)
        films.push({ node, canvas, film: feature.film, time: 0 })
      }
    }
    const notes = !index && state.updatePanel.notes.length ? state.updatePanel.notes : item.notes
    if (notes?.length || item.other) {
      const notesPanel = element('section', 'update-notes')
      this.notes = notesPanel
      notesPanel.hidden = item.features.length > 0
      attr(notesPanel, 'aria-label', t['update.other'])
      if (item.other) show(notesPanel, item.other)
      for (const line of notes ?? []) notesPanel.append(element(line.heading ? 'h4' : 'p', '', line.text))
      this.features.append(notesPanel)
    } else if (item.known && !item.features.length) this.features.append(element('p', '', t['update.repairs']))
    for (const feature of item.features) show(this.features, feature)
    this.stop = play(films)
  }
}
customElements.define('update-page', UpdatePage)
