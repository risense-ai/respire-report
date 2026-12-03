import { test } from 'node:test'
import assert from 'node:assert/strict'
import { createBackgroundStatus } from '../src/composables/useBackgroundStatus.ts'

const health = { daemon: 'running', queue_counts: {}, issues: [] }
const service = { code: 'ok', installed: true, running: true, autostart: true }

test('shared status keeps confirmed values during refresh and coalesces concurrent reads', async () => {
  let reads = 0
  let finish
  const status = createBackgroundStatus({
    health: async () => health,
    control: async () => {
      reads++
      if (reads === 2) await new Promise(resolve => { finish = resolve })
      return service
    },
  })
  await status.refresh()
  const first = status.refresh()
  const second = status.refresh()
  await Promise.resolve()
  assert.equal(status.service.value.autostart, true)
  assert.equal(status.health.value.daemon, 'running')
  assert.equal(reads, 2)
  finish()
  await Promise.all([first, second])
  assert.equal(reads, 2)
})

test('a confirmed autostart change is visible to all pages', async () => {
  let enabled = true
  const status = createBackgroundStatus({ health: async () => health, control: async action => {
    if (action === 'autostart-off') enabled = false
    return { ...service, autostart: enabled }
  } })
  await status.refresh()
  await status.control('autostart-off')
  assert.equal(status.service.value.autostart, false)
})
