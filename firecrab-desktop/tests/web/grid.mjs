// Run with node --test tests/web/grid.mjs after the dashboard's npm ci.
import { test } from 'node:test'
import assert from 'node:assert/strict'
import { createRequire } from 'node:module'
import { fileURLToPath } from 'node:url'

const require = createRequire(new URL('../../../firecrab-frontend/package.json', import.meta.url))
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
