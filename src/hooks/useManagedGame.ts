import { useEffect, useMemo, useState } from 'react';
import { useGameStore } from '@/stores/gameStore';
import { useSafeNavigate } from '@/router/navigation';
import type { Game } from '@/api/types/game';

export function useManagedGame(gameId?: string): { game: Game | null; loading: boolean } {
  const games = useGameStore(s => s.games);
  const safeNavigate = useSafeNavigate();
  const [loading, setLoading] = useState(true);
  const [missing, setMissing] = useState(false);

  const game = useMemo(
    () => games.find(g => g.id === gameId || g.name === gameId) ?? null,
    [games, gameId],
  );

  useEffect(() => {
    let cancelled = false;
    (async () => {
      try {
        if (!useGameStore.getState().games.length) {
          await useGameStore.getState().init();
        }
      } catch {
        // 保留现有 store 状态
      }
      if (cancelled) return;
      const found = useGameStore.getState().games.find(g => g.id === gameId || g.name === gameId) ?? null;
      if (found) {
        useGameStore.getState().setSelectedGame(found.id);
        setMissing(false);
      } else {
        setMissing(true);
      }
      setLoading(false);
    })();
    return () => {
      cancelled = true;
    };
  }, [gameId]);

  useEffect(() => {
    if (!loading && missing) {
      safeNavigate('/game-list');
    }
  }, [loading, missing, safeNavigate]);

  return { game, loading };
}
