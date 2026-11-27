<script setup lang="ts">
import { onMounted, onUnmounted, shallowRef } from 'vue'
import { bridge, errorText, STATUS_REFRESH_INTERVAL_MS, type ControlReport } from '../services/bridge'

const service = shallowRef<ControlReport | null>(null)
const busy = shallowRef(false)
const message = shallowRef('')
const error = shallowRef('')

const refreshing = shallowRef(false)
let timer: ReturnType<typeof setInterval> | undefined
async function refresh() {
  if (refreshing.value) return
  refreshing.value = true
  try { service.value = await bridge.control('status'); error.value = '' }
  catch (cause) { if (String(cause) !== 'service_busy') { service.value = null; error.value = errorText(cause) } }
  finally { refreshing.value = false }
}

async function updateAutostart(event: Event) {
  const input = event.target as HTMLInputElement
  const desired = input.checked
  // 操作完成前保持实际状态；失败时不显示未生效的选择。
  input.checked = service.value?.autostart ?? false
  if (refreshing.value || busy.value) return
  busy.value = true; message.value = ''; error.value = ''
  try {
    service.value = await bridge.control(desired ? 'autostart-on' : 'autostart-off')
    if (service.value.autostart !== desired) throw new Error('autostart_update_unconfirmed')
    message.value = desired ? '已开启登录后自动启动。' : '已关闭登录后自动启动，当前运行的后台不受影响。'
  } catch (cause) { await refresh(); error.value = errorText(cause) }
  finally { busy.value = false }
}

onMounted(() => { void refresh(); timer = setInterval(() => { if (!busy.value && !document.hidden) void refresh() }, STATUS_REFRESH_INTERVAL_MS) })
onUnmounted(() => { if (timer) clearInterval(timer) })
</script>

<template>
  <div>
    <p class="page-intro">管理本机程序的启动方式。</p>
    <div v-if="message" class="callout" role="status">{{ message }}</div>
    <div v-if="error" class="callout error" role="alert">{{ error }}</div>
    <section class="panel">
      <h2>启动设置</h2>
      <label class="switch-row">
        <span><strong>登录 Windows 后自动启动后台</strong><small>开启后，后台异常退出会重试；设置窗口或托盘运行时定期检查并恢复。手动停止后台优先，重新打开程序后恢复自动检查。</small></span>
        <input type="checkbox" role="switch" :checked="service?.autostart === true" :disabled="busy || refreshing || !service?.installed || service.autostart == null" @change="updateAutostart" />
      </label>
      <p class="muted small">{{ !service ? (error ? '启动状态未确认，请刷新重试。' : '正在读取启动状态…') : !service.installed ? '请先在总览安装本机后台。' : service.autostart == null ? '启动状态未确认，请刷新重试。' : service.autostart ? '当前已开启。' : '当前已关闭；新任务仍可能唤醒后台。' }}</p>
      <button class="button" :disabled="busy" @click="refresh">刷新状态</button>
    </section>
  </div>
</template>
