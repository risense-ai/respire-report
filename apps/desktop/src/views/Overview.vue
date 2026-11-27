<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref } from 'vue'
import type { HealthReport } from '../generated/contracts'
import { bridge, errorText, STATUS_REFRESH_INTERVAL_MS, STATUS_REFRESH_MINUTES, type ControlReport } from '../services/bridge'
import { useUnsavedChanges } from '../composables/useUnsavedChanges'
const emit = defineEmits<{ changed: []; navigate: [page: 'guide']; 'first-use': [] }>()
const health = ref<HealthReport | null>(null)
const service = ref<ControlReport | null>(null)
const message = ref('')
const error = ref('')
const statusError = ref('')
const busy = ref(false)
const mailReady = ref(false)
const installation = ref<Awaited<ReturnType<typeof bridge.installationInfo>> | null>(null)
const targetDirectory = ref('')
const setupNeeded = computed(() => !mailReady.value || !installation.value?.installed)
useUnsavedChanges({ dirty: () => !!targetDirectory.value, busy: () => busy.value, discard: () => { targetDirectory.value = '' } })
async function copyFirstUse() {
  if (!installation.value?.first_use_prompt) return
  try { await navigator.clipboard.writeText(installation.value.first_use_prompt); message.value = '新电脑使用提示词已复制，可交给该电脑上的 Agent 执行。' }
  catch { error.value = '复制失败，请展开提示词并手动复制。' }
}
async function chooseDirectory() {
  if (!installation.value?.can_choose_directory || !targetDirectory.value.trim()) return
  busy.value = true; error.value = ''
  try { await bridge.selectDataDirectory(targetDirectory.value.trim()); targetDirectory.value = '' }
  catch (e) { error.value = errorText(e) }
  finally { busy.value = false }
}
async function loadSetup() {
  const [mailResult, installationResult] = await Promise.allSettled([bridge.loadMail(), bridge.installationInfo()])
  if (mailResult.status === 'fulfilled') mailReady.value = mailResult.value.mail.has_secret && !!mailResult.value.mail.recipient
  if (installationResult.status === 'fulfilled') {
    installation.value = installationResult.value
    if (installation.value.can_choose_directory) emit('first-use')
  }
}
let refreshing = false
let timer: ReturnType<typeof setInterval> | undefined
async function refresh() {
  if (refreshing) return
  refreshing = true
  try {
    const results = await Promise.allSettled([bridge.health(), bridge.control('status')])
    statusError.value = ''
    if (results[0].status === 'fulfilled') health.value = results[0].value
    else { health.value = null; statusError.value = errorText(results[0].reason) }
    if (results[1].status === 'fulfilled') service.value = results[1].value
    // 自动恢复或显式控制可能短暂占用服务管理锁；下一轮刷新会重新确认。
    else if (String(results[1].reason) !== 'service_busy') {
      service.value = null; statusError.value = errorText(results[1].reason)
    }
    emit('changed')
  } finally { refreshing = false }
}
async function act(action: 'install' | 'start' | 'stop' | 'pause' | 'resume') {
  busy.value = true; message.value = ''; error.value = ''
  try { const result = await bridge.control(action); message.value = `${action === 'install' ? '后台安装' : action === 'start' ? '后台启动' : action === 'stop' ? '后台停止' : action === 'pause' ? '通知暂停' : '通知恢复'}：${result.code}`; await refresh() }
  catch (e) { error.value = errorText(e) }
  finally { busy.value = false }
}
onMounted(() => { void refresh(); void loadSetup(); timer = setInterval(() => { if (!busy.value && !document.hidden) void refresh() }, STATUS_REFRESH_INTERVAL_MS) })
onUnmounted(() => { if (timer) clearInterval(timer) })
</script>
<template>
  <div>
    <p class="page-intro">查看通知是否在本机接收、排队与投递。每 {{ STATUS_REFRESH_MINUTES }} 分钟自动刷新，关闭此窗口不会停止独立后台。</p>
    <div v-if="message" class="callout" role="status">{{ message }}</div><div v-if="error || statusError" class="callout error" role="alert">{{ error || statusError }}</div>
    <section v-if="setupNeeded" class="panel">
      <h2>首次使用</h2>
      <p class="muted small">按引导安装后台、测试邮箱、设置通知规则、接入工具并验证真实任务。</p>
      <button class="button primary" @click="emit('navigate', 'guide')">打开使用引导</button>
    </section>
    <details v-if="installation?.can_choose_directory" class="panel"><summary>首次安装：选择数据目录（可选）</summary><p class="muted small">默认目录通常无需调整。仅全新实例可以选择；这不会迁移已有安装或凭据。</p><p class="small">当前目录：{{ installation.data_dir }}</p><div class="form-row"><input v-model.trim="targetDirectory" aria-label="新实例的数据目录" placeholder="完整绝对路径" :disabled="busy" /><button class="button" :disabled="busy || !targetDirectory.trim()" @click="chooseDirectory">使用此目录</button></div></details>
    <details v-if="installation?.first_use_prompt" class="panel"><summary>新电脑使用：让 Agent 协助安装</summary><p class="muted small">可独立复制此提示词，无需本机迁移包。邮箱授权码仅在目标电脑私密输入。</p><button class="button" @click="copyFirstUse">复制新电脑使用提示词</button><details><summary>查看提示词</summary><textarea readonly :value="installation.first_use_prompt" rows="8" aria-label="新电脑使用提示词" style="width:100%" /></details></details>
    <div class="grid">
      <section class="panel" data-tour="background"><h2>本机后台</h2><p class="muted small">{{ health?.daemon === 'running' ? '正在运行。已接入工具产生的事件会进入本机队列。' : '未确认运行。新事件可能暂存，实时邮件无法保证。' }}</p><div class="metric-row"><div><div class="metric">{{ health?.daemon === 'running' ? '运行中' : health?.daemon === 'stopped' ? '未运行' : '未确认' }}</div><div class="metric-label">当前状态</div></div><div><div class="metric">{{ !service ? '未确认' : !service.installed ? '未安装' : service.autostart == null ? '未确认' : service.autostart ? '已开启' : '已关闭' }}</div><div class="metric-label">登录后启动</div></div></div><div class="actions"><button v-if="service && !service.installed" data-tour="background-install" class="button primary" :disabled="busy" @click="act('install')">安装本机后台</button><button v-if="service?.installed && health?.daemon !== 'running'" data-tour="background-start" class="button primary" :disabled="busy" @click="act('start')">启动后台</button><button v-if="health?.daemon === 'running'" class="button" :disabled="busy" @click="act('pause')">暂停通知</button><button v-if="health?.daemon === 'running'" class="button" :disabled="busy" @click="act('resume')">恢复通知</button><button v-if="health?.daemon === 'running'" class="button danger" :disabled="busy" @click="act('stop')">停止后台</button><button class="button" :disabled="busy" @click="refresh">刷新状态</button></div></section>
      <section class="panel"><h2>最近投递流</h2><p class="muted small">这里展示真实队列计数，不推测收件箱是否收到。</p><ol class="timeline"><li><div class="timeline-copy"><strong>收到并排队</strong><small>{{ health?.queue_counts.queued ?? '—' }} 条等待处理</small></div></li><li><div class="timeline-copy"><strong>等待重试或认证</strong><small>{{ health?.queue_counts.retry_wait ?? '—' }} 条重试等待 · {{ health?.queue_counts.auth_blocked ?? '—' }} 条认证受阻</small></div></li><li><div class="timeline-copy"><strong>SMTP 已接受</strong><small>{{ health?.queue_counts.sent ?? '—' }} 条；仍需自行确认收件箱</small></div></li><li><div class="timeline-copy"><strong>投递结果不确定</strong><small>{{ health?.queue_counts.delivery_unknown ?? '—' }} 条；默认不会自动再发</small></div></li></ol></section>
    </div>
    <section v-if="health?.issues.length" class="panel"><h2>需要注意</h2><div class="list"><div v-for="issue in health.issues" :key="issue.code" class="list-row"><div><strong>{{ issue.message }}</strong><small class="mono">{{ issue.code }}</small></div></div></div></section>
  </div>
</template>
