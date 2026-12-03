<script setup lang="ts">
import { shallowRef } from 'vue'
import { errorText } from '../services/bridge'
import { useBackgroundStatus } from '../composables/useBackgroundStatus'

const { service, refreshing, changing, serviceError, refresh, control } = useBackgroundStatus()
const busy = shallowRef(false)
const message = shallowRef('')
const error = shallowRef('')

async function refreshPage() { error.value = ''; await refresh() }


async function updateAutostart(event: Event) {
  const input = event.target as HTMLInputElement
  const desired = input.checked
  // 操作完成前保持实际状态；失败时不显示未生效的选择。
  input.checked = service.value?.autostart ?? false
  if (refreshing.value || changing.value || busy.value) return
  busy.value = true; message.value = ''; error.value = ''
  try {
    const result = await control(desired ? 'autostart-on' : 'autostart-off')
    if (result.autostart !== desired) throw new Error('autostart_update_unconfirmed')
    message.value = desired ? '已开启登录后自动启动。' : '已关闭登录后自动启动，当前运行的后台不受影响。'
  } catch (cause) { error.value = errorText(cause) }
  finally { busy.value = false }
}

</script>

<template>
  <div>
    <p class="page-intro">管理本机程序的启动方式。</p>
    <div v-if="message" class="callout" role="status">{{ message }}</div>
    <div v-if="error || serviceError" class="callout error" role="alert">{{ error || serviceError }}</div>
    <section class="panel">
      <h2>启动设置</h2>
      <label class="switch-row">
        <span><strong>登录 Windows 后自动启动后台</strong><small>开启后，Windows 每 5 分钟独立检查并恢复后台，无需打开设置窗口。手动停止会暂停自动检查；再次登录、主动启动、重新打开程序或接入工具产生新任务时可恢复。</small></span>
        <input v-if="service?.autostart != null" type="checkbox" role="switch" :checked="service.autostart" :disabled="busy || changing || refreshing || !!serviceError || !service.installed" @change="updateAutostart" />
      </label>
      <p class="muted small">{{ serviceError ? '启动状态读取失败，已保留上次确认的设置；请刷新重试。' : !service ? '正在读取启动状态…' : !service.installed ? '请先在总览安装本机后台。' : service.autostart == null ? '启动状态未确认，请刷新重试。' : service.autostart ? '当前已开启。' : '当前已关闭；新任务仍可能唤醒后台。' }}</p>
      <button class="button" :disabled="busy || changing || refreshing" @click="refreshPage">{{ refreshing ? '正在刷新…' : '刷新状态' }}</button>
    </section>
  </div>
</template>
