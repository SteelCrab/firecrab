import { attr, button, element, iconButton, words } from './app.js'
import { action, label } from './ai.js'
import { copy } from './guest-actions.js'
import { fileView } from './work.js'

function spans(node, parts) {
  for (const part of parts) {
    let content = part.text
    if (part.code) content = element('code', '', content)
    if (part.bold) content = element('strong', '', content)
    if (part.italic) content = element('em', '', content)
    if (part.gone) content = element('del', '', content)
    node.append(content)
    if (part.link && part.text !== part.link) {
      node.append(' ', element('bdi', 'chat-address', part.link))
    }
  }
  return node
}

function table(block) {
  const header = element('tr')
  for (const parts of block.head) header.append(spans(element('th'), parts))
  const body = element('tbody')
  for (const cells of block.rows) {
    const row = element('tr')
    for (const parts of cells) row.append(spans(element('td'), parts))
    body.append(row)
  }
  const table = element('table', '', element('thead', '', header), body)
  const scroll = element('div', 'chat-table', table)
  scroll.tabIndex = 0
  return scroll
}

function code(block) {
  const pre = element('pre', '', element('code', '', block.text))
  pre.tabIndex = 0
  const copyCode = iconButton('copy', words.COPY, (_, node) => copy(pre.textContent, node))
  const bar = element('div', 'chat-code-head', element('bdi', '', block.lang), copyCode)
  return element('div', 'chat-code', bar, pre)
}

function blocks(node, items) {
  for (const item of items) node.append(blockNode(item))
  return node
}

function blockNode(block) {
  switch (block.type) {
    case 'Title': {
      const title = element('div', 'chat-title')
      attr(title, 'role', 'heading')
      attr(title, 'aria-level', block.level)
      return spans(title, block.spans)
    }
    case 'List': {
      const list = element(block.first == null ? 'ul' : 'ol')
      if (block.first != null) attr(list, 'start', block.first)
      for (const item of block.items) list.append(blocks(element('li'), item))
      return list
    }
    case 'Quote': return blocks(element('blockquote'), block.blocks)
    case 'Code': return code(block)
    case 'Table': return table(block)
    case 'Line': return element('hr')
    default: return spans(element('p'), block.spans)
  }
}

export function updateMessage(node, old, item) {
  if (!old || !item.blocks || old === item) return
  const blocks = item.blocks
  let i = 0
  while (i < blocks.length && JSON.stringify(blocks[i]) === JSON.stringify(old.blocks[i])) i++
  if (blocks[i]?.type === 'Code' && old.blocks[i]?.type === 'Code') {
    const code = node.children[i].querySelector('code')
    if (code) {
      code.textContent = blocks[i].text
      i++
    }
  }
  while (node.children.length > i) node.lastChild.remove()
  for (; i < blocks.length; i++) node.append(blockNode(blocks[i]))
  if (item.cut) node.append(element('p', 'chat-note', label('ai.cut')))
}

export function message(item) {
  if (item.type === 'Note') return element('p', 'chat-note', item.text)
  if (item.type === 'Plan') {
    const list = element('ul', 'chat-plan')
    for (const line of item.lines) {
      const row = element('li', '', line.text)
      row.dataset.state = line.state
      list.append(row)
    }
    return list
  }
  const node = item.type === 'Person' ? element('div', 'chat-me', item.text)
    : blocks(element('div', 'chat-prose'), item.blocks)
  node.classList.toggle('chat-thought', item.type === 'Thought')
  if (item.cut) node.append(element('p', 'chat-note', label('ai.cut')))
  return node
}

let serial = 0

function alternatives(node, query) {
  const group = element('fieldset')
  const name = 'chat-choices-' + ++serial
  group.append(element('legend', '', query.head || query.text))
  if (query.head && query.text) group.append(element('p', '', query.text))
  const checks = query.options.map(([title, detail]) => {
    const input = element('input')
    input.type = query.many ? 'checkbox' : 'radio'
    input.name = name
    const text = element('span', '', title)
    if (detail) text.append(element('small', '', detail))
    group.append(element('label', 'chat-option', input, text))
    return input
  })
  const own = element('input')
  if (query.free) {
    own.type = query.secret ? 'password' : 'text'
    own.autocomplete = query.secret ? 'new-password' : 'off'
    own.placeholder = label('ai.other_answer')
    attr(own, 'aria-label', own.placeholder)
    group.append(own)
    if (!query.many) {
      own.addEventListener('input', () => {
        if (own.value) for (const input of checks) input.checked = false
      })
      for (const input of checks) input.addEventListener('change', () => { own.value = '' })
    }
  }
  node.append(group)
  return () => {
    const values = checks.flatMap((input, i) => input.checked ? [i] : [])
    if (own.value.trim()) values.push(own.value)
    return [query.id, values]
  }
}

function command(value) {
  const pre = element('pre', 'chat-command', value)
  pre.tabIndex = 0
  return pre
}

export function question(head, card) {
  if (card.answer) return element('div', 'chat-me', card.answer)
  const title = element('p', 'chat-question-title', card.title)
  title.id = 'chat-question-' + ++serial
  const node = element('section', 'chat-question', title)
  attr(node, 'aria-labelledby', title.id)
  if (card.detail) node.append(element('p', 'chat-note', card.detail))
  const body = card.body
  if (body.type === 'Command') {
    if (body.folder) node.append(element('code', 'chat-folder', body.folder))
    node.append(command(body.line))
  } else if (body.type === 'Grant') {
    for (const line of body.lines) node.append(command(line))
  } else if (body.type === 'Files') {
    for (const file of body.files) node.append(fileView(file))
  } else if (body.type === 'Address') node.append(command(body.address))
  if (card.risk) node.append(element('p', 'chat-risk', card.risk))
  for (const reason of card.why) node.append(element('p', 'chat-note', reason))
  if (card.always) node.append(element('p', 'chat-note', card.always))

  const buttons = element('div', 'chat-actions')
  let pending = false
  async function answer(choice) {
    if (pending || !node.isConnected) return
    pending = true
    for (const button of buttons.children) button.disabled = true
    const sent = await action({ op: 'answer', chat: head.id, ask: card.id, key: card.key, choice })
    if (sent) {
      for (const input of node.querySelectorAll('input')) input.value = ''
    } else {
      pending = false
      for (const button of buttons.children) button.disabled = false
      check()
    }
  }
  let check = () => {}
  if (body.type === 'Choices') {
    const fields = body.queries.map(query => alternatives(node, query))
    const read = () => fields.map(get => get())
    const send = button(label('ai.send'), (_, __, clicks) => {
      if (clicks < 2) answer({ Told: read() })
    }, 'button strong')
    check = () => { send.disabled = pending || read().some(([, values]) => !values.length) }
    node.addEventListener('input', check)
    check()
    buttons.append(send)
  }
  for (const [choice, title] of card.buttons) {
    const control = button(title, (_, __, clicks) => {
      if (clicks < 2) answer(choice)
    }, choice === 'Once' ? 'button strong' : 'button')
    buttons.append(control)
  }
  node.append(buttons)
  if (head.following) {
    for (const control of node.querySelectorAll('input,button')) control.disabled = true
  }
  return node
}
