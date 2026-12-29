import { resourcePage } from './resources.js'
import { sign } from './sidebar.js'
import { changeButton } from './icons.js'
import { announce, remedies, copyButton, mark, attr, button, closeMenu, dialog, element, failure, icon, iconButton, input, menuButton,
  act, enabled, request, state, text, visible, words } from './app.js'
import { providerMark } from './ai.js'
import './updater.js'
import { scene } from './scenes.js'
import { demonstration } from './film.js'
import { questions } from './plan.js'
import { terminalPage } from './terminal.js'

function problem(error) {
  return error.status === 503 ? words.busy : words.changed
}

function retry(error, run) {
  return element('div', 'read-error', element('p', 'problem', error), button(words.TRY_AGAIN, run, 'button'))
}

function destination(node, value) {
  visible(node, value)
  if (value) node.replaceChildren(icon('warning'), value)
}

function header(title, path, back) {
  const heading = element('h1', '', title)
  heading.tabIndex = -1
  const row = element('header', '', heading)
  if (path) heading.title = 'firecrab ' + path
  if (back) {
    const go = iconButton('left', words.BACK, back)
    go.classList.add('back')
    row.prepend(go)
  }
  return row
}

function chatMatches(hits, open) {
  const title = words.text['ai.chat_search']
  const group = element('div', 'chat-matches', element('h2', '', title))
  attr(group, 'role', 'group')
  attr(group, 'aria-label', title)
  function highlight(cls, spans) {
    const node = element('bdi', cls)
    for (const span of spans) node.append(span.matched ? element('mark', '', span.text) : span.text)
    return node
  }
  for (const hit of hits) {
    const vm = state.vms?.find(item => item.id === hit.vm)
    const head = state.ai?.vms[hit.vm]?.heads.find(item => item.id === hit.chat)
    const excerpt = highlight('chat-match-excerpt', hit.piece)
    const when = element('time', '', hit.when)
    const context = element('small', '', element('bdi', '', vm?.name ?? hit.vm), when)
    const name = highlight('chat-match-title', hit.title)
    name.title = name.textContent
    const body = element('div', 'chat-match-body', name, excerpt, context)
    const row = button(body, () => open(hit.vm, hit.chat), 'chat-match')
    if (vm) mark(context, vm, 12)
    if (head) row.prepend(providerMark(head.provider, 16))
    else if (vm) mark(row, vm, 16)
    group.append(row)
  }
  return group
}

export function commandPage(catalog, onPage, openChat, visit) {
  const search = input('')
  attr(search, 'role', 'combobox')
  attr(search, 'aria-expanded', false)
  attr(search, 'aria-autocomplete', 'list')
  const detail = element('section', 'command')
  const commands = new Map()
  let group, form, results, chosen = 0, disposed = false
  let origin, pending, enter, options = []

  function read(answer) {
    search.placeholder = words.FIND_COMMAND
    attr(search, 'aria-label', words.FIND_COMMAND)
    catalog = answer
    commands.clear()
    for (const item of catalog.groups) {
      for (const command of item.commands) commands.set(command.path, { ...command, group: item.key, groupName: item.name })
    }
    if (group) group = catalog.groups.find(item => item.key === group.key)
  }

  function leaveForm() {
    form?.dispose()
    form = null
    pending = null
    closeMenu()
  }

  function actions(items, byType = false) {
    const list = element('div', 'actions')
    let last, parent = list
    for (const cmd of items) {
      if (byType && last !== cmd.kind) {
        last = cmd.kind
        parent = element('section', '', element('h2', '', last))
        attr(parent, 'role', 'group')
        attr(parent, 'aria-label', last)
        list.append(parent)
      }
      const name = element('b')
      if (!group) {
        const vm = cmd.vm && state.vms.find(item => item.id === cmd.vm)
        if (vm) {
          mark(name, vm, 17)
          name.classList.add('identity')
        } else {
          const picture = !cmd.page || cmd.page === 'commands' ? icon('prompt', 17)
            : ['ai.new_chat', 'sandbox.new'].includes(cmd.page) ? icon('plus', 17) : sign(cmd.page)
          const cell = element('span', '', picture)
          attr(cell, 'aria-hidden', true)
          name.append(cell)
        }
      }
      name.append(cmd.name)
      if (cmd.page || cmd.vm) {
        const row = button(name, () => cmd.page === 'commands' ? find(true) : visit(cmd))
        parent.append(row)
        continue
      }
      const row = button(name, () => open(cmd.path))
      const section = cmd.groupName ?? commands.get(cmd.path)?.groupName
      row.title = ['firecrab ' + cmd.display, section, cmd.about].filter(Boolean).join('\n')
      parent.append(row)
    }
    return list
  }

  function panel() {
    if (group?.key === 'update' && state.updates) return detail.querySelector('update-page')?.refresh()
    const node = detail.querySelector('.status-panel')
    const card = state[group?.key + 'Panel']
    if (!node || !card) return
    const version = JSON.stringify(card)
    if (node.version === version) return
    node.version = version
    const focused = document.activeElement
    const restore = node.contains(focused)
    const previous = node.querySelector('details')
    if (previous) node.notesOpen = previous.open
    const title = node.querySelector('b') || element('b')
    if (restore && focused !== title) node.focusPath = focused.dataset.path
    let target
    title.tabIndex = -1
    attr(title, 'role', 'status')
    attr(title, 'aria-live', 'polite')
    if (card.on != null) title.dataset.on = card.on
    else delete title.dataset.on
    const head = element('div')
    head.append(title)
    const controls = element('div', 'status-controls')
    const sizes = element('div')
    if (card.detail) sizes.append(element('span', '', card.detail))
    for (const item of card.buttons) {
      if (item.path === 'notes') continue
      const run = () => {
        if (item.path === 'start') return act('service')
        if (item.path === 'retry') return request('nav', { page: 'retryService' }).catch(() => failure(words.changed))
        if (item.path === 'check') return request('nav', { page: 'checkUpdate' }).catch(() => failure(words.changed))
        open(item.path, item.path === 'update' ? { '--apply': 'true' } : {})
      }
      const row = item.key === 'e' ? sizes : controls
      const control = button(item.label, run, item.path === 'update' ? 'button strong' : 'button')
      control.dataset.path = item.path
      if (item.path === node.focusPath) target = control
      row.append(control)
    }
    if (controls.childNodes.length) head.append(controls)
    node.replaceChildren(head)
    if (sizes.childNodes.length) node.append(sizes)
    if (card.note) node.append(element('p', '', card.note))
    const notes = card.buttons.find(b => b.path === 'notes')
    if (notes) {
      const list = element('details')
      list.open = Boolean(node.notesOpen)
      const summary = element('summary', '', notes.label)
      summary.dataset.path = 'notes'
      if (node.focusPath === 'notes') target = summary
      list.append(summary)
      for (const line of card.notes) list.append(element(line.heading ? 'h4' : 'p', '', line.text))
      node.append(list)
    }
    title.textContent = card.title
    if (restore) (target || title).focus({ preventScroll: true })
  }

  function show(key) {
    leaveForm()
    results = origin = null
    group = catalog.groups.find(item => item.key === key)
    onPage(group?.key ?? 'search')
    window.scrollTo(0, 0)
    if (!group) {
      search.value = ''
      find()
      search.focus({ preventScroll: true })
      return
    }
    const item = group
    if (item.key === 'update' && state.updates) {
      const page = element('update-page')
      page.go = place => visit({ place })
      detail.replaceChildren(page)
      return
    }
    const heading = header(item.name, item.root)
    heading.firstChild.title = [heading.firstChild.title, item.about].filter(Boolean).join('\n')
    const create = item.commands.find(c => / (create|add|import)$/.test(c.path))
    if (create) heading.append(button(create.name, () => open(create.path), 'button strong'))
    const where = element('p', 'elsewhere')
    destination(where, item.elsewhere)
    detail.replaceChildren(heading)
    if (item.key === 'service' || item.key === 'update') {
      detail.append(element('section', 'status-panel'))
      panel()
    }
    const card = scene(item.key, heading)
    if (card) detail.append(card)
    detail.append(where)
    const summary = element('summary', '', item.count)
    const more = element('details', 'command-list', summary, actions(item.commands))
    more.open = !item.list
    if (item.list) {
      const list = element('div', 'listing')
      detail.append(list)
      load(list, item.list, more)
    }
    detail.append(more)
  }

  async function load(list, path, more) {
    if (!list.firstChild) list.append(element('p', '', words.LOADING))
    const again = () => load(list, path, more)
    try {
      const answer = await request('table', { path })
      if (disposed || !detail.contains(list)) return
      if (answer.error) {
        more.open = true
        return list.replaceChildren(retry(answer.error, again), remedies(answer.issue ?? {}))
      }
      list.replaceChildren()
      if (answer.warning) list.append(element('p', 'elsewhere', icon('warning'), answer.warning))
      if (!answer.rows.length) {
        more.open = true
        return list.append(element('p', '', answer.empty))
      }
      list.append(table(answer, commands, open))
    } catch (error) {
      more.open = true
      list.replaceChildren(retry(problem(error), again))
    }
  }

  function choose(at, reveal = true) {
    if (!options.length) return
    chosen = (at % options.length + options.length) % options.length
    for (const [i, row] of options.entries()) attr(row, 'aria-selected', i === chosen)
    attr(search, 'aria-activedescendant', options[chosen].id)
    if (reveal && results.isConnected) options[chosen].scrollIntoView({ block: 'nearest' })
  }

  let all = false
  async function find(groups = false) {
    all = groups === true
    const query = search.value.trim()
    attr(search, 'aria-expanded', false)
    search.removeAttribute('aria-controls')
    search.removeAttribute('aria-activedescendant')
    pending = results = null
    options = []
    const heading = header(query ? words.FOUND : all ? words.ALL_COMMANDS : words.FIND_COMMAND, null,
      () => { if (!back()) visit({ page: 'back' }) })
    if (!all && !query) heading.querySelector('h1').hidden = true
    if (detail.firstChild !== search) detail.replaceChildren(search, heading)
    else {
      while (detail.lastChild !== search) detail.lastChild.remove()
      detail.append(heading)
    }
    try {
      let items = Array.from(commands.values()), hits = [], issue
      if (!all) {
        const loading = pending = request('find', { query })
        const chats = query && openChat && state.ai
          ? request('chat', { op: 'find', query }).catch(error => ({ error: problem(error) })) : null
        const [paths, found] = await Promise.all([loading, chats])
        if (loading !== pending || disposed) return
        const kind = words.text[query ? 'command.title' : 'search.recent']
        items = paths.map(path => typeof path === 'string' && commands.has(path)
          ? { ...commands.get(path), kind } : path).filter(hit => hit && typeof hit !== 'string')
        hits = found?.hits ?? []
        issue = found?.error
      }
      if (!items.length && !hits.length) {
        return detail.append(issue ? retry(issue, find) : element('p', '', words.NOT_FOUND))
      }
      results = actions(all ? [] : items, !all)
      if (all) {
        results.replaceChildren(...catalog.groups.map(item =>
          element('section', '', element('h2', '', item.name), actions(item.commands))))
      }
      if (hits.length) results.append(chatMatches(hits, (vm, chat) => openChat(vm, chat)))
      options = Array.from(results.querySelectorAll('button'))
      results.id = 'found'
      attr(search, 'aria-controls', 'found')
      attr(search, 'aria-expanded', true)
      attr(results, 'role', 'listbox')
      attr(results, 'aria-label', words.FOUND)
      for (const [i, row] of options.entries()) {
        row.id = 'found-' + i
        attr(row, 'role', 'option')
        row.addEventListener('focus', () => choose(i, false))
      }
      detail.append(results)
      if (issue) detail.append(retry(issue, find))
      choose(Math.min(chosen, options.length - 1))
      if (enter === query && search === document.activeElement) {
        enter = null
        options[chosen].click()
      }
    } catch (error) {
      if (!disposed && !group && !form && search.value.trim() === query) detail.append(retry(problem(error), find))
    }
  }

  function open(path, values = {}, translate = false) {
    const cmd = commands.get(path)
    if (!cmd) return show(group?.key)
    leaveForm()
    if (!translate) {
      origin = { nodes: Array.from(detail.childNodes), opener: document.activeElement, scroll: window.scrollY }
    }
    const heading = header(cmd.name, cmd.display, back)
    heading.lastChild.title += '\n' + cmd.about
    detail.replaceChildren(heading)
    if (!translate) window.scrollTo(0, 0)
    heading.querySelector('h1').focus({ preventScroll: true })
    form = commandForm(detail, cmd, values, () => !disposed && form?.heading === heading, translate, changed, show)
    if (!translate) onPage('command', path)
  }

  function changed(message) {
    back()
    const list = detail.querySelector('.listing')
    if (list && group?.list) load(list, group.list, detail.querySelector('.command-list'))
    announce(message)
  }

  function back() {
    if (!form) {
      if (group || !search.value && !all) return false
      show('search')
      return true
    }
    leaveForm()
    onPage('back')
    if (!origin) {
      if (group) show(group.key)
      else find()
      return true
    }
    detail.replaceChildren(...origin.nodes)
    const target = group ? origin.opener : search
    if (target?.isConnected) target.focus({ preventScroll: true })
    window.scrollTo(0, origin.scroll)
    origin = null
    return true
  }

  search.addEventListener('input', () => {
    enter = null
    chosen = 0
    find()
  })
  detail.addEventListener('keydown', event => {
    if (event.isComposing || form || group) return
    const step = { ArrowUp: -1, ArrowDown: 1 }[event.key]
    if (!options.length) {
      if (event.target !== search) return
      if (step) chosen += step
      else if (event.key === 'Enter') enter = search.value.trim()
      else return
      event.preventDefault()
      return
    }
    if (step) {
      event.preventDefault()
      choose(chosen + step)
      if (results.contains(event.target)) options[chosen].focus({ preventScroll: true })
    } else if (event.key === 'Enter' && event.target === search) {
      event.preventDefault()
      options[chosen].click()
    }
  })

  read(catalog)
  return {
    detail, search, back, show, open,
    get current() { return form ? commands.get(form.path)?.group : undefined },
    dispose() {
      disposed = true
      leaveForm()
    },
    refresh(next) {
      if (next) read(next)
      if (form) {
        origin = null
        form.refresh()
      } else if (group) {
        const more = detail.querySelector('.command-list')
        if (!more) return show(group.key)
        text(more.firstChild, group.count)
        more.lastChild.replaceWith(actions(group.commands))
        destination(detail.querySelector('.elsewhere'), group.elsewhere)
        const list = detail.querySelector('.listing')
        if (list && group.list) load(list, group.list, more)
      } else find()
    },
    language(next, changed = onPage, nextChat = openChat, nextVisit = visit) {
      onPage = changed
      openChat = nextChat
      visit = nextVisit
      read(next)
      origin = null
      if (form) open(form.path, form.values, true)
      else if (group) show(group.key)
      else find()
    },
    run() { form?.run() },
    showing(path, id) { return form?.showing(path, id) },
    update() { if (form) form.update(); else panel() },
  }
}

function table(data, commands, open) {
  const head = element('tr')
  const body = element('tbody')
  const node = element('table', 'items', element('thead', '', head), body)
  // Reserve room for code such as a subnet, but don't let a long name size the table.
  let total = 0, main = 0
  for (const [i, column] of data.columns.entries()) {
    const cell = element('th', column.less ? 'less' : '', column.title)
    const width = value => value.slice(0, 22).replace(/[^ -~]/g, 'xx').length
    const chars = data.rows.reduce((n, row) => Math.max(n, width(row.cells[i])), width(column.title))
    const weight = Math.min(22, Math.max(6, chars) + 3)
    cell.style.setProperty('--weight', weight)
    total += weight
    if (!column.less) main += weight
    cell.scope = 'col'
    head.append(cell)
  }
  node.style.setProperty('--total', total)
  node.style.setProperty('--main', main)
  head.append(element('th'))
  for (const item of data.rows) {
    const row = element('tr')
    item.cells.forEach((value, i) => {
      const { less, code } = data.columns[i]
      const cell = element('td', less ? 'less' : '', element(code ? 'code' : 'span', '', value))
      if (i === 0 && (item.network || item.vm)) {
        const label = element('div', 'identity', cell.firstChild)
        if (item.network) {
          const badge = changeButton(22)
          badge.update('net:' + item.network, 'line:globe')
          label.prepend(badge)
        } else {
          const sandbox = state.vms.find(vm => vm.id === item.vm)
          if (sandbox) mark(label, sandbox, 18)
        }
        cell.append(label)
      }
      if (item.image && i === 0) {
        const name = element('bdi', '', item.image.name)
        const label = element('div', 'image-label', name)
        if (item.image.alias) label.append(element('code', '', item.image.alias))
        mark(label, { logo: item.image.logo, on: true }, 20)
        cell.replaceChildren(label)
      }
      cell.title = i === 1 && item.image?.version ? item.image.version : value
      row.append(cell)
    })
    const last = element('td')
    if (item.menu.length) {
      const menu = menuButton(false, () => item.menu.map(({ path, values, warning }, i) => ({
        id: path, label: commands.get(path).name + (warning ? '…' : ''),
        separate: warning && !item.menu[i - 1]?.warning,
        run: () => open(path, values),
      })))
      const opener = menu.firstChild
      attr(opener, 'aria-label', item.more)
      row.tabIndex = 0
      row.addEventListener('keydown', event => {
        if (event.target !== row || event.key !== 'Enter') return
        event.preventDefault()
        opener.click()
      })
      row.addEventListener('dblclick', event => {
        if (!menu.contains(event.target)) opener.click()
      })
      last.append(menu)
    }
    row.append(last)
    body.append(row)
  }
  return node
}

function commandForm(detail, cmd, preset, current, translate, changed, openGroup) {
  const { path } = cmd
  const heading = detail.firstChild
  if (path === 'service resorce' || path === 'service resource') return resourcePage(detail, path, current)
  const where = element('p', 'elsewhere')
  const error = element('p', 'problem')
  const values = { ...preset }
  const fields = questions(change)
  const empty = element('p', 'plan-empty')
  const edit = path === 'vm update' && scene('edit', heading)
  const film = edit ? null : demonstration(path, heading)
  const movie = edit || film.node
  const typed = element('p')
  const copy = copyButton(words.COPY, () => preview.line)
  const toggle = button('', (_, node) => act('commandLine', {open: !state.commandLine}, node), 'line-toggle')
  const status = element('p')
  attr(status, 'aria-live', 'polite')
  const go = button(cmd.name, (_, node, count) => { if (count < 2) run(true) }, 'button strong')
  const output = transcript(path)
  const problems = element('div')
  let problemId
  typed.dir = 'ltr'
  const screen = element('div', 'screen', element('div', 'typed preview', typed, copy),
    output.removed, output.node)
  const card = element('section', 'line', element('div', 'run-command', toggle,
    element('div', 'run-status', status, output.copy), go), screen, problems)
  const loading = element('p', '', words.LOADING)
  detail.append(movie, loading)
  let terminal, focusRun
  let preview, pending = false, editing = false
  let checking, started, lastRun, timer, opened, reloading, submitted
  let revision = state.around, automatic = !translate, running = false

  async function start() {
    try {
      const first = await request('form', { path, values, resume: !translate, load: true })
      if (!current()) return
      if (first.resumed) Object.assign(values, first.resumed)
      loading.replaceWith(where, error, empty, fields.node, card)
      show(first)
    } catch (err) {
      loading.replaceWith(retry(problem(err), () => {
        detail.replaceChildren(heading, movie, loading)
        start()
      }))
    }
  }

  function change(name, value) {
    if (typeof name === 'string' && values[name] === value) return
    film?.pause()
    opened = null
    editing = true
    if (typeof name === 'object') Object.assign(values, name)
    else values[name] = value
    if (name === '--api' || name === '--host') {
      for (const item of preview.fields) {
        if (item.source && item.source !== 'host list') {
          delete values[item.name]
        }
      }
      clearTimeout(reloading)
      if (name !== '--api') return check(false, true)
      reloading = setTimeout(() => check(false, true), 600)
    }
    check()
  }

  async function check(resume = false, load = false) {
    if (!current()) return false
    const answer = checking = request('form', { path, values: resume ? {} : values, resume, load })
    try {
      const next = await answer
      if (answer !== checking || !current()) return false
      if (resume && !editing && next.resumed) Object.assign(values, next.resumed)
      show(next)
      return true
    } catch (err) {
      if (answer === checking && current()) failure(problem(err))
    } finally {
      if (answer === checking) checking = null
    }
  }

  function show(next) {
    preview = next
    destination(where, next.elsewhere)
    text(error, next.error ?? '')
    visible(error, next.error)
    if (typed.textContent !== next.line) {
      typed.replaceChildren()
      for (const word of next.line.split(' ')) {
        if (typed.childNodes.length) typed.append(' ')
        typed.append(element('span', '', word))
      }
    }
    text(empty, next.none ?? '')
    visible(empty, next.none)
    visible(fields.node, !next.none)
    visible(card, !next.none)
    fields.show(next)
    update()
    if (automatic && !editing && next.read && next.valid && !next.none && !next.warning &&
        !next.terminal && !state.runs[path]?.running && detail.isConnected) {
      automatic = false
      run()
    }
  }

  function update() {
    if (!preview || !current()) return
    enabled(toggle, true)
    attr(toggle, 'aria-expanded', state.commandLine)
    text(toggle, words.text[state.commandLine ? 'command.hide_line' : 'command.show_line'])
    const run = state.runs[path]
    if (run?.changed && run.id === submitted && detail.isConnected) {
      submitted = null
      changed(run.message)
      return
    }
    const finished = running && !run?.running
    running = Boolean(run?.running)
    if (!pending && (revision !== state.around || finished || run && lastRun !== run.id)) {
      const resume = run && lastRun !== run.id && run.id !== preview.match && !editing && !Object.keys(preset).length
      lastRun = run?.id
      revision = state.around
      check(Boolean(resume), finished && !preview.read)
    }
    const same = run && run.id === preview.match
    const busy = same && run.running
    const waiting = Boolean(run?.waiting)
    fields.lock(Boolean(busy || waiting || pending))
    clearTimeout(timer)
    status.classList.toggle('failed', Boolean(same && run.failed))
    if (busy) {
      if (started?.id !== run.id) started = { id: run.id, at: performance.now() - (preview.elapsed ?? 0) }
      const seconds = Math.floor((performance.now() - started.at) / 1000)
      const form = new Intl.PluralRules(words.locale).select(seconds)
      text(status, words.running[form].replace('{count}', seconds))
      if (detail.isConnected) timer = setTimeout(update, 1000)
    } else text(status, waiting || same ? run.status : opened ?? '')
    go.disabled = waiting || (!busy && !preview.valid)
    attr(go, 'aria-disabled', go.disabled || pending || Boolean(run?.running && !same))
    visible(status.parentNode, Boolean(status.textContent || same && run.lines))
    const danger = !same && preview.warning && preview.danger
    go.className = danger ? 'button danger' : 'button strong'
    const fallback = same && run.failedStart
    const embedded = Boolean(same && run.terminal && !fallback)
    visible(toggle, !embedded)
    visible(typed.parentNode, embedded || state.commandLine)
    text(go, fallback ? words.text['term.window'] : busy ? run.terminal ? words.text['ai.stop'] : words.STOP
      : same && preview.read ? words.RUN_AGAIN : preview.terminal ? words.RUN_IN_TERMINAL : cmd.name)
    const issue = same && run.issue
    const id = issue && run.id
    if (problemId !== id) {
      problemId = id
      problems.replaceChildren(...(issue ? [remedies(issue)] : []))
    }
    output.update(same && !waiting && !issue && !run.terminal ? run : null)
    if (embedded) {
      if (!terminal) {
        film?.pause()
        terminal = terminalPage({ command: go })
        screen.append(terminal.node)
      }
      terminal.showCommand(run.terminal, focusRun === run.id && detail.isConnected)
      focusRun = null
    } else if (terminal) {
      terminal.dispose()
      terminal.node.remove()
      terminal = null
    }
  }

  async function run(fromButton = false) {
    if (!preview || !current() || pending || preview.none) return
    const active = state.runs[path]
    if (active?.waiting || (!fromButton && active?.terminal)) return
    if (active?.failedStart && active.id === preview.match) {
      if (fromButton) await submit(preview.line, active.id)
      return
    }
    if (active?.running) {
      if (active.id !== preview.match) return
      try {
        await request('stop', { path, id: active.id })
      } catch (err) {
        failure(problem(err))
      }
      return
    }
    if (!preview.valid) return fields.focusProblem()
    pending = true
    update()
    const checked = await check()
    if (!current()) return
    pending = false
    update()
    if (!checked || preview.none) return
    if (!preview.valid) return fields.focusProblem()
    if (!detail.isConnected) return
    if (!preview.warning) return submit()
    const line = preview.line
    const cls = preview.danger ? 'delete warning' : 'warning'
    go.focus({ preventScroll: true })
    const body = [element('p', '', preview.warning)]
    if (!preview.danger) body.unshift(element('p', 'path', line))
    dialog(true, cls, preview.question, body, preview.confirm, node => {
      node.close()
      submit(line)
    }, () => current())
  }

  async function submit(confirm, external) {
    if (pending || !current()) return
    pending = true
    update()
    try {
      const filled = Object.fromEntries(preview.fields.filter(f => f.value).map(f => [f.name, f.value]))
      const result = await request('run', { path, values: filled, confirm, window: external })
      if (result.page === 'update' && current()) return openGroup('update')
      if (result.error) failure(result.error)
      if (result.id) {
        preview.match = submitted = result.id
        if (preview.terminal) focusRun = result.id
      }
      opened = result.opened
    } catch (err) {
      const reason = err.status === 409 ? await err.text().catch(() => '') : ''
      if (reason) preview.match = null
      failure(reason || problem(err))
    } finally {
      pending = false
      update()
    }
  }

  start()
  return {
    heading, path, values, run, update,
    dispose() {
      clearTimeout(timer)
      clearTimeout(reloading)
      terminal?.dispose()
      film?.dispose()
    },
    refresh() { if (preview) check(false, true) },
    showing(name, id) {
      return path === name && (pending || preview?.match === id || (!editing && !Object.keys(preset).length))
    },
  }
}

function transcript(path) {
  const node = element('pre')
  node.tabIndex = 0
  attr(node, 'role', 'region')
  attr(node, 'aria-label', words.output)
  const removed = element('p', 'removed', words.OUTPUT_REMOVED)
  removed.hidden = true
  const copy = copyButton(words.COPY_RESULT, () => node.textContent)
  let id, revision, from = 0, offset = 0, reading, target

  function update(run) {
    target = run
    if (id !== run?.id) {
      id = run?.id
      reading = revision = null
      from = offset = 0
      node.replaceChildren()
      removed.hidden = true
      node.classList.remove('long')
    }
    visible(node, run?.lines)
    visible(copy, run?.lines && !run.running)
    copy.disabled = Boolean(reading) || Boolean(run && revision !== run.revision)
    node.classList.toggle('err', Boolean(run?.failed))
    if (!run || reading || revision === run.revision || !node.isConnected) return
    read()
  }

  async function read() {
    const task = reading = request('output', { path, id, from, offset, revision })
    try {
      const part = await task
      if (reading !== task) return
      const follow = node.scrollTop + node.clientHeight >= node.scrollHeight - 2
      if (part.reset) node.replaceChildren()
      else if (!offset && node.lastChild && !node.lastChild.data.endsWith('\n')) node.lastChild.remove()
      if (part.text.length > 4096 && part.text.split('\n').some(line => line.length > 4096)) node.classList.add('long')
      const end = part.text.lastIndexOf('\n') + 1
      // Keep the unfinished last line in one text node. Progress can replace it.
      if (offset && !part.reset) node.lastChild.appendData(part.text.slice(0, end || undefined))
      else if (end) node.append(part.text.slice(0, end))
      if (end < part.text.length && (end || !offset || part.reset)) node.append(part.text.slice(end))
      visible(removed, part.removed)
      if (follow) node.scrollTop = node.scrollHeight
      from = part.from
      offset = part.more ? part.offset : 0
      revision = part.revision
      reading = null
      if (part.more || target.revision > revision) read()
      else copy.disabled = false
    } catch (err) {
      if (reading !== task) return
      reading = null
      revision = target.revision
      if (err.status !== 409) failure(problem(err))
    }
  }

  return { node, removed, copy, update }
}
