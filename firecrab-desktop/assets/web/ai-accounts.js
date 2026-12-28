import { act, attr, button, copy, element, enabled, icon, mark, menuButton, newSandbox, rows,
  state, text, visible, words } from './app.js'
import { action, label, providerMark } from './ai.js'
import { openTerminal } from './terminal.js'
import { panel } from './guest-actions.js'
import { sign } from './sidebar.js'

function gauge() {
  const name = element('span')
  const amount = element('b')
  const fill = element('i')
  const meter = element('span', 'ai-meter', fill)
  const reset = element('small')
  const node = element('div', 'ai-gauge', name, meter, amount, reset)
  attr(meter, 'aria-hidden', true)
  node.update = item => {
    text(name, item.label)
    text(amount, item.value)
    text(reset, item.reset ?? '')
    node.dataset.tone = item.tone
    visible(meter, item.percent != null)
    if (item.percent != null) fill.style.width = Math.min(100, Math.max(0, item.percent)) + '%'
  }
  return node
}

function progress() {
  const title = element('span')
  const status = element('span')
  const time = element('small')
  const row = element('li', '', status, title, time)
  row.update = step => {
    text(title, step.label)
    text(time, step.took ?? '')
    if (row.dataset.state === step.state) return
    row.dataset.state = step.state
    if (step.state === 'Done') status.replaceChildren(icon('check', 14))
    else if (step.state === 'Failed') status.replaceChildren(icon('warning', 14))
    else status.replaceChildren(element('i'))
  }
  return row
}

function copyLine(title) {
  const value = element('code')
  const control = button(title, (_, node) => {
    if (value.isConnected && value.textContent) copy(value.textContent, node)
  }, 'button')
  const row = element('div', 'ai-code', value, control)
  row.update = content => {
    text(value, content ?? '')
    visible(row, content)
  }
  return row
}

function login(cancel) {
  const guide = element('p')
  const address = copyLine(label('sandbox.copy_address'))
  const code = copyLine(label('ai.login.copy'))
  const status = element('p')
  attr(status, 'role', 'status')
  const node = element('div', 'ai-login', guide, address, code, status, cancel)
  node.update = agent => {
    const data = agent.login
    visible(guide, data?.url)
    text(guide, label(data?.code ? 'ai.login.enter' : 'ai.login_browser'))
    address.update(data?.url)
    code.update(data?.code)
    text(status, agent.error || label('ai.login.wait'))
    status.classList.toggle('problem', Boolean(agent.error))
  }
  return node
}

function offer(provider, op, run, cancel) {
  const install = op === 'prepare'
  const prompt = element('b', '', install ? label('ai.install_here', { agent: provider }) : label('ai.update'))
  const program = element('p')
  const terms = element('a', '', label('ai.terms'))
  terms.target = '_blank'
  terms.rel = 'noopener noreferrer'
  const confirm = button(install ? label('ai.install.agent', { agent: provider }) : label('ai.update'), (_, node, clicks) => {
    if (clicks < 2) run(op, node)
  }, 'button strong')
  const steps = element('ul', 'ai-progress')
  attr(steps, 'role', 'status')
  const node = element('div', 'ai-offer', prompt, program, terms, steps,
    element('div', 'ai-confirm', cancel, confirm))
  node.update = (agent, busy) => {
    const facts = agent.install
    text(program, [facts.program + ' ' + facts.version, facts.size,
      label('ai.install.source', { host: facts.host })].join(' · '))
    program.title = facts.url
    terms.href = agent.terms
    rows(steps, agent.progress, (_, index) => index, progress)
    visible(confirm, !busy)
  }
  return node
}

function installing(agent) {
  const steps = agent?.progress
  if (!steps?.length || steps.some(step => ['Unknown', 'Failed'].includes(step.state))) return false
  // Check, download and installation arrive separately, with a gap between them.
  return steps.length < 3 || steps.some(step => step.state !== 'Done')
}

function detailMode(kind, signing, busy, updating) {
  if (signing) return 'login'
  if (kind === 'Missing') return 'prepare'
  if (kind === 'Old' || busy || (updating && kind === 'Ready')) return 'update'
  if (kind === 'NoLogin') return 'signin'
}

function account(vm, provider, page) {
  const name = element('bdi')
  const status = element('small')
  const details = element('div', 'ai-account-title', name, status)
  const usage = element('div', 'ai-usage')
  const buttons = element('div', 'ai-account-controls')
  const line = element('div', 'ai-account-row', details, usage, buttons)
  const extra = element('div', 'ai-account-detail')
  const node = element('section', 'ai-account', line, extra)
  let pending = false

  async function run(op, control) {
    if ((pending && op !== 'cancel') || !node.isConnected) return
    pending = true
    const result = await action({ op, vm, provider }, control)
    pending = false
    if (!node.isConnected) return
    if (result?.needsOn) page.select(vm, provider)
    if (result?.terminal) openTerminal(result.terminal, true)
  }
  function select() { page.select(vm, provider) }
  function startLogin(_, control, clicks) {
    if (clicks > 1) return
    select()
    if (!page.agent(vm, provider)?.signingIn) run('login', control)
  }
  function cancel() {
    const agent = page.agent(vm, provider)
    if (agent?.signingIn || installing(agent)) run('cancel')
    page.clear()
  }
  function controls(kind) {
    switch (kind) {
      case 'Ready':
        return menuButton(false, () => [
          { id: 'update', label: label('ai.update'), run: () => page.select(vm, provider, true) },
          { id: 'logout', label: label('ai.logout'), separate: true, run: () => run('logout') },
        ])
      case 'Off':
        return button(words.TURN_ON, (_, node) => act('start', { vm }, node), 'button')
      case 'Failed':
        return button(words.TRY_AGAIN, (_, node) => run('refresh', node), 'button')
      case 'Missing':
        return button(label('ai.install'), select, 'button')
      case 'Old':
        return button(label('ai.update'), select, 'button')
      case 'NoLogin':
        return button(label('ai.login'), startLogin, 'button')
      case 'active':
        return button(label('word.open'), select, 'button')
      default:
        return element('span')
    }
  }
  node.update = sandbox => {
    const agent = page.agent(vm, provider)
    const kind = agent?.state ?? 'Loading'
    const active = page.selected(vm, provider)
    const busy = installing(agent)
    const signing = agent?.signingIn
    if (active && busy) page.updating = false
    const mode = active && detailMode(kind, signing, busy, page.updating)

    attr(node, 'aria-label', provider + ' · ' + sandbox.name)
    mark(line, sandbox, 16)
    text(name, sandbox.shortName)
    name.title = sandbox.name
    const stateText = signing ? label('ai.login.wait') : agent?.label || label('guest.checking')
    text(status, [stateText, agent?.version].filter(Boolean).join(' · '))
    status.dataset.tone = agent?.tone ?? 'Quiet'
    rows(usage, agent?.gauges ?? [], (_, index) => index, gauge)
    const key = mode ? 'none' : signing || busy ? 'active' : kind
    const control = panel(buttons, key, () => controls(key))
    if (key === 'Off') enabled(control, sandbox.can.start)
    if (key === 'Ready') {
      const title = label('word.more_for', { item: sandbox.name })
      attr(control.firstChild, 'aria-label', title)
      control.firstChild.title = title
    }
    if (!mode || document.hidden) {
      extra.replaceChildren()
      return
    }
    const detail = panel(extra, mode, () => {
      const close = button(words.CANCEL, cancel, 'button')
      if (mode === 'login') return login(close)
      if (mode === 'signin') {
        const guide = label(provider === 'Claude' ? 'ai.login.claude' : 'ai.login.device', { provider })
        return element('div', 'ai-confirm', element('p', '', guide), close,
          button(label('ai.login'), startLogin, 'button strong'))
      }
      return offer(provider, mode, run, close)
    })
    detail.update?.(agent, busy)
  }
  return node
}

function group(provider, page) {
  const count = element('span')
  const head = button(providerMark(provider, 17), () => {
    if (!list.hidden && page.provider === provider) page.clear()
    toggle(list.hidden)
  }, 'ai-provider-head')
  head.append(element('b', '', provider), count, icon('right', 15))
  const active = element('div')
  const inactive = element('div')
  const amount = element('small')
  const fold = button(label('manage.off'), () => {
    if (!inactive.hidden && Array.from(inactive.children).some(row => page.selected(row.key, provider))) page.clear()
    expand(inactive.hidden)
  })
  fold.append(amount)
  const off = element('section', 'guest-off', fold, inactive)
  const list = element('div', '', active, off)
  const node = element('section', 'ai-provider', head, list)
  function toggle(open) {
    visible(list, open)
    attr(head, 'aria-expanded', open)
  }
  function expand(open) {
    visible(inactive, open)
    attr(fold, 'aria-expanded', open)
  }
  toggle(true)
  expand(false)
  node.update = vms => {
    const on = vms.filter(vm => vm.running)
    const stopped = vms.filter(vm => !vm.running)
    const signed = on.filter(vm => page.agent(vm.id, provider)?.state === 'Ready').length
    text(count, signed ? signed.toLocaleString(words.lang) : '')
    visible(count, signed)
    visible(off, stopped.length)
    text(amount, stopped.length.toLocaleString(words.lang))
    const make = vm => account(vm, provider, page)
    rows(active, on, vm => vm.id, make)
    rows(inactive, stopped, vm => vm.id, make)
    if (page.provider !== provider) return
    toggle(true)
    if (stopped.some(vm => vm.id === page.vm)) expand(true)
    return [...active.children, ...inactive.children].find(row => row.key === page.vm)
  }
  return node
}

export function accounts(context) {
  const notice = element('div', 'ai-account-notice', sign('image'),
    element('div', '', element('b', '', label('ai.accounts.where')), element('p', '', label('ai.accounts.private'))))
  const empty = element('div', 'ai-account-empty', element('p', '', label('containers.none')),
    button(words.NEW, key => newSandbox(key), 'button strong'))
  let askedVm, askedProvider, resume = false, reveal = false, disposed = false
  const page = {
    agent: context.agent,
    selected(vm, provider) { return vm === page.vm && provider === page.provider },
    select(vm, provider, updating = false) {
      if (askedVm !== vm || askedProvider !== provider) resume = false
      page.vm = vm
      page.provider = provider
      page.updating = updating
      reveal = true
      draw()
    },
    clear() { page.select(null, null) },
  }
  const groups = ['Codex', 'Claude'].map(name => group(name, page))
  const list = element('div', 'ai-account-list', ...groups)
  const node = element('div', 'ai-accounts', notice, list, empty)
  function draw() {
    if (disposed) return
    const vms = state.vms ?? []
    visible(empty, !vms.length)
    visible(list, vms.length)
    let selected
    for (const group of groups) selected = group.update(vms) ?? selected
    if (!selected || document.hidden) return
    if (reveal) {
      reveal = false
      requestAnimationFrame(() => {
        if (!disposed && selected.isConnected) selected.scrollIntoView({ block: 'nearest' })
      })
    }
    const agent = page.agent(page.vm, page.provider)
    if (resume && agent?.state === 'Ready' && !installing(agent)) {
      resume = false
      const { vm, provider } = page
      queueMicrotask(() => {
        if (!disposed && page.selected(vm, provider)) context.ready(vm, provider)
      })
    }
  }
  function update(vm, provider) {
    if (askedVm === vm && askedProvider === provider) return draw()
    askedVm = vm
    askedProvider = provider
    resume = Boolean(vm && provider)
    page.select(vm, provider)
  }
  document.addEventListener('visibilitychange', draw)
  function dispose() {
    disposed = true
    document.removeEventListener('visibilitychange', draw)
    list.replaceChildren()
  }
  return { node, update, dispose }
}
