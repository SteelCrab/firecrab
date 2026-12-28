import { attr, button, element, failure, iconButton, request, state, svg, words } from './app.js'
import { scene } from './scenes.js'
import { demonstration } from './film.js'
import { Film } from './scene.js'

function send(action, place) {
  request('nav', { page: 'updater', action, place }).catch(() => failure(words.changed))
}

export function updateCard(open) {
  const card = element('div', 'update-card')
  let last
  card.refresh = () => {
    const u = state.updates, t = words.text
    card.hidden = !state.updateCard
    if (card.hidden) return
    const heading = t[u.manual ? 'update.newin' : 'update.new'].replace('{version}', u.latest || u.current)
    const busy = u.waiting || u.step != null
    const key = [heading, busy, state.updateStatus, words.lang].join()
    if (last === key) return
    last = key
    const row = element('div', '', button(heading, open))
    if (!busy) row.append(iconButton('close', t['update.later'], () => send('later')))
    const label = t[u.manual || busy ? 'update.look' : 'command.update.name']
    card.replaceChildren(row, element('small', '', state.updateStatus), button(label, open, 'button strong'))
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
    const help = element('details', '', element('summary', '', t['update.how']))
    help.ontoggle = () => {
      if (help.open) {
        this.usage = demonstration('update')
        help.append(scene('update'), this.usage.node)
      } else {
        this.usage?.dispose()
        help.replaceChildren(help.firstChild)
      }
    }
    this.again = button(t['update.again'], () => {
      request('nav', { page: 'checkUpdate' }).catch(() => failure(words.changed))
      window.scrollTo(0, 0)
    }, 'button')
    this.auto = element('input')
    this.auto.type = 'checkbox'
    this.auto.onchange = () => send(this.auto.checked ? 'on' : 'off')
    this.replaceChildren(this.head, this.tablist, this.features, help, this.again,
      element('label', '', this.auto, t['update.automatic']))
    this.refresh()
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
    this.again.hidden = busy
    this.auto.checked = u.automatic
    const rev = [u.revision, u.current, busy, u.download, state.lang].join()
    if (rev !== this.rev) {
      this.rev = rev
      request('nav', { page: 'updates' }).then(list => {
        if (rev !== this.rev) return
        const keepNotes = this.features.querySelector('details')?.open
        this.list = list
        this.show(Math.max(0, list.findIndex(e => e.version === edition)))
        const details = this.features.querySelector('details')
        if (keepNotes && details) details.open = true
        if (back != null) {
          window.scrollTo(0, back)
          back = null
        }
      }).catch(() => { this.rev = null })
    }
    const key = JSON.stringify([u, state.updateWork, panel.title])
    if (this.last === key) return
    this.last = key
    const title = !u.latest && !u.done && (u.automatic || state.updateProblem) && panel.title || state.updateTitle
    const heading = element('h2', '', title)
    attr(heading, 'aria-live', 'polite')
    const info = element('div', '', heading, element('p', '', state.updateDetail))
    const row = element('div', 'update-row', info)
    this.head.replaceChildren(row)
    if (u.waiting || u.step === 0 || u.step === 1) row.append(button(t['word.cancel'], () => send('cancel'), 'button'))
    if (state.updateProblem && u.latest && !busy) this.head.append(element('p', 'problem', panel.title))
    if (u.failure) this.head.append(element('p', 'problem', u.failure))
    if (u.command) this.head.append(element('p', '', t['update.hand']))
    if (u.manualCommand) this.head.append(element('p', '', t['update.hand'] + ' ' + u.manualCommand))
    if (u.inApp && u.step == null) this.head.append(element('p', '', t['update.in_app']))
    if (u.latest && !busy) {
      row.append(button(state.updateAction, () => {
        if (u.download) window.open('https://github.com/SteelCrab/firecrab/releases/latest', '_blank', 'noopener')
        else send('install')
      }, 'button strong'))
      if (!u.download) {
        if (state.updateWork) this.head.append(element('div', 'update-row', element('p', 'problem', state.updateWork),
          button(t['update.wait'], () => send('wait'), 'button')))
      }
    }
    if (u.step != null) {
      const steps = element('ol')
      for (const [i, name] of ['fetch', 'verify', 'service', 'in_app'].entries()) {
        const step = element('li', '', t['update.' + name])
        if (i === 0) step.append(' · ' + Math.floor(u.bytes / 1e6) + ' / ' + Math.ceil(u.total / 1e6) + ' MB')
        if (i < u.step) step.append(' ✓')
        if (i === u.step) attr(step, 'aria-current', 'step')
        steps.append(step)
      }
      const bar = element('progress')
      bar.max = 4
      bar.value = u.step || u.bytes / Math.max(1, u.total)
      this.head.append(steps, bar)
    }
    if (u.done && u.destination && this.went !== u.destination) {
      this.went = u.destination
      this.go(u.destination)
    }
  }
  show(index) {
    this.stop?.()
    const item = this.list[index], u = state.updates, t = words.text
    this.features.replaceChildren()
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
      if (newer(entry.version, u.current)) tab.append(element('span', '', ' •'))
      tab.onkeydown = e => {
        if (!['ArrowRight', 'ArrowLeft'].includes(e.key)) return
        e.preventDefault()
        select(i + (e.key === 'ArrowRight' ? 1 : -1))
      }
      this.tablist.append(tab)
    }
    const films = [], upcoming = newer(item.version, u.current)
    const show = (parent, feature) => {
      const row = element('div', 'update-row', element('div', '', element('h3', '', feature.title),
        element('p', '', feature.sentence)))
      const place = feature.place
      if (place && !u.waiting && u.step == null && (!upcoming || !u.download)) {
        row.append(button(t[upcoming ? 'update.upgrade_go' : 'update.go'], () => {
          if (upcoming) {
            send('install', place)
            window.scrollTo(0, 0)
          } else {
            back = scrollY
            this.go(place)
          }
        }, 'button'))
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
    for (const feature of item.features) show(this.features, feature)
    const notes = !index && state.updatePanel.notes.length ? state.updatePanel.notes : item.notes
    if (notes?.length || item.other) {
      const details = element('details', '', element('summary', '', t['update.other']))
      details.open = !item.features.length
      if (item.other) show(details, item.other)
      for (const line of notes ?? []) details.append(element(line.heading ? 'h4' : 'p', '', line.text))
      this.features.append(details)
    } else if (item.known && !item.features.length) this.features.append(element('p', '', t['update.repairs']))
    this.stop = play(films)
  }
}
customElements.define('update-page', UpdatePage)
