// From firecrab-desktop, install playwright-core locally and run node --test tests/web/grid.mjs.
import { test } from 'node:test'
import assert from 'node:assert/strict'
import { createRequire } from 'node:module'
import { fileURLToPath } from 'node:url'

const require = createRequire(import.meta.url)
const { chromium } = require('playwright-core')
const css = fileURLToPath(new URL('../../assets/web/app.css', import.meta.url))

test('blank cells and a status dot keep the same list columns', async () => {
  const browser = await chromium.launch({ headless: true })
  try {
    const page = await browser.newPage()
    await page.setContent('<main class="list-rows"></main>')
    await page.addStyleTag({ path: css })
    for (const width of [400, 560, 635, 736, 952]) {
      for (const dir of ['ltr', 'rtl']) {
        const rows = await page.evaluate(({ width, dir }) => {
          document.documentElement.dir = dir
          const list = document.querySelector('main')
          list.style.width = width + 'px'
          list.innerHTML = [0, 1, 2, 3].map(i => {
            const icon = i ? '<i class="row-icon"></i>' : ''
            const dot = i % 2 ? '<i style="width:6px;height:6px"></i>' : ''
            const action = i === 1 ? '' : '<button class="row-action">Open</button>'
            const end = i === 2 ? '' : '<button class="row-end icon">…</button>'
            return '<div class="list-row ' + (i ? 'with-picture' : '') + '">' + icon +
              '<span class="row-name">Name</span><span class="row-detail">Version</span>' +
              '<span class="row-state">' + dot + 'On</span>' + action + end + '</div>'
          }).join('')
          return Array.from(list.children, row => {
            const xs = ['name', 'state', 'action', 'end'].map(name =>
              row.querySelector('.row-' + name)?.getBoundingClientRect().x ?? null)
            const box = row.getBoundingClientRect()
            return { xs: xs.map(x => x === null ? null : x - box.x), h: box.height }
          })
        }, { width, dir })
        for (const [i, row] of rows.entries()) {
          assert.equal(row.h, i ? 52 : 44)
          row.xs.forEach((x, j) => {
            if (x !== null) assert.equal(x, rows[0].xs[j])
          })
        }
        if (dir === 'ltr') {
          assert.equal(rows[0].xs[0], 44)
          assert.ok(Math.abs(rows[0].xs[3] + 28 - width) < 0.1)
        }
      }
    }
  } finally {
    await browser.close()
  }
})

test('the address and the Internet switch stay in the overview grid at every width', async () => {
  const browser = await chromium.launch({ headless: true })
  try {
    const page = await browser.newPage()
    await page.setContent('<main id="sandbox"></main>')
    for (const file of ['app', 'sidebar', 'edit']) {
      await page.addStyleTag({ path: fileURLToPath(new URL('../../assets/web/' + file + '.css', import.meta.url)) })
    }
    for (const width of [400, 560, 635, 736, 952]) {
      for (const dir of ['ltr', 'rtl']) {
        const measures = await page.evaluate(({ width, dir }) => {
          const main = document.querySelector('main')
          main.dir = dir
          main.style.width = width + 'px'
          main.innerHTML = ['network-list', 'port-list', 'folders'].map((kind, i) => {
            const row = i === 2 ? 'folder' : 'with-detail'
            const name = i === 2 ? 'row-title' : 'row-name'
            const detail = i === 2 ? '' : '<bdi class="row-detail">172.31.240.10</bdi>'
            const state = i ? '<span class="row-state">Synced</span>' :
              '<button class="row-state row-switch" role="switch" aria-checked="true"></button>'
            const button = i === 1 ? '' : '<button class="button row-action">Edit</button>'
            return '<section class="sandbox-list list-rows ' + kind + '">' +
              '<div class="list-row with-picture ' + row + '"><i class="row-icon"></i>' +
              '<span class="' + name + '">Name</span>' + detail + state + button +
              '<button class="icon row-end">×</button></div></section>'
          }).join('')
          const edge = dir === 'rtl' ? 'right' : 'left'
          return [...main.querySelectorAll('.list-row')].map(row => {
            const x = selector => row.querySelector(selector)?.getBoundingClientRect()[edge]
            return {
              height: row.offsetHeight,
              start: x('.row-name,.row-title'), state: x('.row-state'), action: x('.row-action'), end: x('.row-end'),
              detail: row.querySelector('.row-detail')?.offsetWidth,
              toggle: row.querySelector('.row-switch')?.offsetWidth,
            }
          })
        }, { width, dir })
        for (const cell of ['start', 'state', 'action', 'end']) {
          const xs = measures.map(m => m[cell]).filter(x => x !== undefined)
          assert.ok(Math.max(...xs) - Math.min(...xs) < 0.01, cell)
        }
        assert.ok(measures.every(m => m.height === 52))
        assert.ok(measures[0].detail > 0)
        assert.equal(measures[0].toggle, 28)
      }
    }
  } finally {
    await browser.close()
  }
})

test('account fields match text fields and the model search keeps its compact layout', async () => {
  const browser = await chromium.launch({ headless: true })
  try {
    const page = await browser.newPage()
    await page.setContent(`
      <input type="text">
      <section class="ai-accounts">
        <div class="provider-top"><input type="search"></div>
        <div class="provider-step"><input type="password"><input type="url"></div>
      </section>
      <div class="chat-models"><input type="search" class="model-search"></div>
    `)
    for (const file of ['app', 'chat', 'ai-accounts']) {
      await page.addStyleTag({ path: fileURLToPath(new URL('../../assets/web/' + file + '.css', import.meta.url)) })
    }
    for (const colorScheme of ['dark', 'light']) {
      await page.emulateMedia({ colorScheme })
      const [text, search, password, url, model] = await page.locator('input').evaluateAll(inputs => {
        return inputs.map(input => {
          const style = getComputedStyle(input)
          const { height, border, borderRadius, backgroundColor, padding, appearance } = style
          input.focus()
          const ring = { border: style.borderColor, shadow: style.boxShadow, outline: style.outline }
          input.blur()
          return { field: { height, border, borderRadius, backgroundColor, padding, ring }, appearance }
        })
      })
      assert.notEqual(text.field.ring.shadow, 'none')
      for (const input of [search, password, url]) assert.deepEqual(input.field, text.field)
      for (const input of [search, model]) assert.equal(input.appearance, 'none')
      assert.equal(model.field.backgroundColor, text.field.backgroundColor)
      assert.equal(model.field.border, text.field.border)
      assert.equal(model.field.borderRadius, '6px')
    }
  } finally {
    await browser.close()
  }
})

test('a tap on a hidden menu selects the row and the next tap reaches its visible menu', async () => {
  const browser = await chromium.launch({ headless: true })
  try {
    const page = await browser.newPage({ hasTouch: true })
    await page.setContent(`<div id="sidebar">
      <div class="vm-row">
        <button class="side-row" style="height:30px">dev</button>
        <div class="menu-at"><button class="icon">…</button></div>
      </div>
    </div>`)
    await page.addStyleTag({ path: fileURLToPath(new URL('../../assets/web/controls.css', import.meta.url)) })
    await page.evaluate(() => {
      const row = document.querySelector('.vm-row')
      row.querySelector('.side-row').onclick = () => row.setAttribute('aria-current', 'true')
      row.querySelector('.icon').onclick = () => row.setAttribute('data-open', 'true')
    })
    const row = page.locator('.vm-row')
    const box = await row.locator('.icon').boundingBox()
    const tap = () => page.touchscreen.tap(box.x + box.width / 2, box.y + box.height / 2)
    await tap()
    assert.equal(await row.getAttribute('aria-current'), 'true')
    assert.equal(await row.getAttribute('data-open'), null)
    await tap()
    assert.equal(await row.getAttribute('data-open'), 'true')
  } finally {
    await browser.close()
  }
})

test('an Arabic host tile keeps the used value before the slash on the right edge', async () => {
  const browser = await chromium.launch({ headless: true })
  try {
    const page = await browser.newPage({ viewport: { width: 735, height: 480 } })
    await page.setContent(`<main dir="rtl" lang="ar" class="usage">
      <div class="usage-total"><bdi>463 GB</bdi><small>/ 500 GB مرتفع</small></div>
    </main>`)
    await page.addStyleTag({ path: fileURLToPath(new URL('../../assets/web/usage.css', import.meta.url)) })
    const total = await page.locator('.usage-total').boundingBox()
    const used = await page.locator('bdi').boundingBox()
    const size = await page.locator('small').boundingBox()
    assert.ok(used.x + used.width <= size.x)
    assert.equal(size.x + size.width, total.x + total.width)
  } finally {
    await browser.close()
  }
})
