<template>
  <span class="stamp" :class="{ 'animate-stamp-in': animate }" role="status">
    <slot />
  </span>
</template>

<script setup lang="ts">
withDefaults(defineProps<{ animate?: boolean }>(), { animate: true })
</script>
