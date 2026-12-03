import { inject, readonly, shallowRef, type InjectionKey } from 'vue'
import type { HealthReport } from '../generated/contracts'
import type { bridge, ControlReport } from '../services/bridge'

type StatusClient = Pick<typeof bridge, 'health' | 'control'>
type ControlAction = Exclude<Parameters<StatusClient['control']>[0], 'status'>

/** 应用窗口内唯一的后台状态。切换菜单不销毁已确认值，也不并发查询计划任务。 */
export function createBackgroundStatus(client: StatusClient, formatError: (cause: unknown) => string = String) {
  const health = shallowRef<HealthReport | null>(null)
  const service = shallowRef<ControlReport | null>(null)
  const refreshing = shallowRef(false)
  const changing = shallowRef(false)
  const healthError = shallowRef('')
  const serviceError = shallowRef('')
  let pending: Promise<void> | null = null

  async function readStatus() {
    // 先读取健康状态，再读计划任务，避免健康回退查询与 status 争用服务锁。
    try { health.value = await client.health(); healthError.value = '' }
    catch (cause) { healthError.value = formatError(cause) }
    try { service.value = await client.control('status'); serviceError.value = '' }
    catch (cause) { serviceError.value = formatError(cause) }
  }

  function refresh(): Promise<void> {
    if (pending) return pending
    if (changing.value) return Promise.resolve()
    refreshing.value = true
    pending = readStatus().finally(() => { pending = null; refreshing.value = false })
    return pending
  }

  /** 状态变更事件可能恰好在读取期间发生，完成旧查询后再读一次。 */
  async function refreshAfterChange() {
    if (pending) await pending
    await refresh()
  }

  async function control(action: ControlAction): Promise<ControlReport> {
    if (changing.value) throw new Error('service_busy')
    changing.value = true
    try {
      if (pending) await pending
      const result = await client.control(action)
      // 暂停/恢复只描述通知状态，返回的 autostart=null 不能覆盖已确认策略。
      if (action !== 'pause' && action !== 'resume') {
        service.value = result
        serviceError.value = ''
      }
      return result
    } finally {
      changing.value = false
      await refresh()
    }
  }

  return { health: readonly(health), service: readonly(service), refreshing: readonly(refreshing), changing: readonly(changing), healthError: readonly(healthError), serviceError: readonly(serviceError), refresh, refreshAfterChange, control }
}

export const backgroundStatusKey: InjectionKey<ReturnType<typeof createBackgroundStatus>> = Symbol('background-status')

export function useBackgroundStatus() {
  const status = inject(backgroundStatusKey)
  if (!status) throw new Error('background_status_provider_missing')
  return status
}
