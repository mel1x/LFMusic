import { ref, watch } from "vue";

export const moodIds = ["mix", "energetic", "relax", "dance", "melancholic"] as const;

export type Familiarity = "fresh" | "balanced" | "favorite";

const SETTINGS_STORAGE_KEY = "lfmusic:mix-settings";
const QUEUE_STORAGE_KEY = "lfmusic:mix-queue";

const selectedMood = ref("mix");
const familiarity = ref<Familiarity>("balanced");
const losslessOnly = ref(false);

interface PersistedMixSettings {
  mood?: string;
  familiarity?: Familiarity;
  losslessOnly?: boolean;
}

(function loadMixSettings() {
  try {
    const raw = localStorage.getItem(SETTINGS_STORAGE_KEY);
    if (!raw) return;
    const parsed = JSON.parse(raw) as PersistedMixSettings;
    if (typeof parsed.mood === "string" && moodIds.some(id => id === parsed.mood)) {
      selectedMood.value = parsed.mood;
    }
    if (parsed.familiarity === "fresh" || parsed.familiarity === "balanced" || parsed.familiarity === "favorite") {
      familiarity.value = parsed.familiarity;
    }
    losslessOnly.value = parsed.losslessOnly === true;
  } catch (e) {
    console.error("Ошибка загрузки настроек микса:", e);
  }
})();

watch([selectedMood, familiarity, losslessOnly], () => {
  try {
    localStorage.setItem(SETTINGS_STORAGE_KEY, JSON.stringify({
      mood: selectedMood.value,
      familiarity: familiarity.value,
      losslessOnly: losslessOnly.value,
    } satisfies PersistedMixSettings));
  } catch (e) {
    console.error("Ошибка сохранения настроек микса:", e);
  }
});

export function useMixSettings() {
  return { selectedMood, familiarity, losslessOnly };
}

export function saveMixQueuePaths(paths: string[]) {
  try {
    localStorage.setItem(QUEUE_STORAGE_KEY, JSON.stringify(paths));
  } catch (e) {
    console.error("Ошибка сохранения очереди микса:", e);
  }
}

export function loadMixQueuePaths(): string[] {
  try {
    const raw = localStorage.getItem(QUEUE_STORAGE_KEY);
    if (!raw) return [];
    const parsed = JSON.parse(raw);
    return Array.isArray(parsed) ? parsed.filter((p): p is string => typeof p === "string") : [];
  } catch (e) {
    console.error("Ошибка загрузки очереди микса:", e);
    return [];
  }
}
