const { test } = require('node:test')
const { execFileSync } = require('node:child_process')

// Component tests replace imports with test doubles. Link the real graph, without starting the UI.
test('the web app imports only symbols its modules export', () => {
  execFileSync(process.execPath, ['--experimental-vm-modules', '--input-type=module', '-'], {
    input: `
      import { SourceTextModule } from 'node:vm'
      import { readFileSync } from 'node:fs'
      import { dirname, join } from 'node:path'

      const modules = new Map()
      function load(file) {
        if (!modules.has(file)) {
          modules.set(file, new SourceTextModule(readFileSync(file, 'utf8'), { identifier: file }))
        }
        return modules.get(file)
      }
      await load('assets/web/app.js').link((path, parent) => load(join(dirname(parent.identifier), path)))
    `,
  })
})
