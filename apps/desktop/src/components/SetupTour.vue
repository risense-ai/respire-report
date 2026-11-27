<script setup lang="ts">
import { computed, onMounted, onUnmounted, shallowRef, useTemplateRef, watch } from 'vue'

const props = defineProps<{
  title: string
  description: string
  targets: readonly string[]
  step: number
  total: number
}>()
const emit = defineEmits<{ previous: []; next: []; close: [] }>()
const heading = useTemplateRef<HTMLElement>('heading')
const spotlight = shallowRef<{ left: number; top: number; width: number; height: number }>()
const spotlightStyle = computed(() => {
  const rect = spotlight.value
  if (!rect) return undefined
  return { left: rect.left + 'px', top: rect.top + 'px', width: rect.width + 'px', height: rect.height + 'px' }
})
let main: HTMLElement | null = null
let target: HTMLElement | null = null
let frame = 0
let resize: ResizeObserver | undefined
let changes: MutationObserver | undefined

function updateSpotlight() {
  if (!main) return
  // 1. 优先高亮当前可用的控件，异步载入时回退到同一步的前置区域。
  const next = props.targets.map(key => main?.querySelector<HTMLElement>('[data-tour="' + key + '"]'))
    .find(element => element?.getClientRects().length) ?? null
  if (next !== target) {
    if (target) resize?.unobserve(target)
    target = next
    if (target) {
      resize?.observe(target)
      target.scrollIntoView({ block: 'nearest' })
    }
  }

  // 2. 仅框住滚动区内可见的部分，避免高亮覆盖标题栏或下方操作区。
  if (!target) { spotlight.value = undefined; return }
  const rect = target.getBoundingClientRect()
  const bounds = main.getBoundingClientRect()
  const left = Math.max(bounds.left, rect.left - 4)
  const top = Math.max(bounds.top, rect.top - 4)
  const right = Math.min(bounds.right, rect.right + 4)
  const bottom = Math.min(bounds.bottom, rect.bottom + 4)
  spotlight.value = right > left && bottom > top ? { left, top, width: right - left, height: bottom - top } : undefined
}

function scheduleSpotlight() {
  if (frame) return
  frame = requestAnimationFrame(() => { frame = 0; updateSpotlight() })
}

watch(() => props.step, () => {
  scheduleSpotlight()
  heading.value?.focus({ preventScroll: true })
}, { flush: 'post' })

onMounted(() => {
  main = document.getElementById('settings-content')
  if (main) {
    resize = new ResizeObserver(scheduleSpotlight)
    resize.observe(main)
    changes = new MutationObserver(scheduleSpotlight)
    changes.observe(main, { childList: true, subtree: true })
    main.addEventListener('scroll', scheduleSpotlight, { passive: true })
  }
  scheduleSpotlight()
  heading.value?.focus({ preventScroll: true })
})

onUnmounted(() => {
  resize?.disconnect()
  changes?.disconnect()
  main?.removeEventListener('scroll', scheduleSpotlight)
  cancelAnimationFrame(frame)
})
</script>

<template>
  <div v-if="spotlightStyle" class="tour-spotlight" :style="spotlightStyle" aria-hidden="true"></div>
  <section class="tour-coach" aria-labelledby="tour-step-title" @keydown.esc.stop="emit('close')">
    <div>
      <div class="tour-progress">实操引导 · 第 {{ step }} / {{ total }} 步</div>
      <h2 id="tour-step-title" ref="heading" tabindex="-1">{{ title }}</h2>
      <p>{{ description }}</p>
    </div>
    <div class="tour-actions">
      <button type="button" class="text-button" @click="emit('close')">退出引导</button>
      <button v-if="step > 1" type="button" class="button" @click="emit('previous')">上一步</button>
      <button type="button" class="button primary" @click="emit('next')">{{ step === total ? '结束引导' : '下一步' }}</button>
    </div>
  </section>
</template>

<style scoped>
.tour-spotlight {
  position: fixed;
  z-index: 20;
  pointer-events: none;
  border-radius: 8px;
  outline: 2px solid var(--accent, #6558d9);
  box-shadow: 0 0 0 200vmax rgb(24 26 50 / 42%);
}
.tour-coach {
  position: relative;
  z-index: 21;
  flex: none;
  display: flex;
  align-items: end;
  justify-content: space-between;
  flex-wrap: wrap;
  gap: 10px 20px;
  padding: 12px 20px;
  background: white;
  color: var(--text);
  border-top: 2px solid var(--accent, #6558d9);
}
.tour-coach > div:first-child { flex: 1 1 280px; }
.tour-progress { color: var(--accent, #6558d9); font-size: 12px; font-weight: 650; }
.tour-coach h2 { margin: 3px 0; font-size: 16px; }
.tour-coach p { margin: 0; font-size: 13px; }
.tour-actions { display: flex; flex-wrap: wrap; gap: 6px; align-items: center; }
</style>
