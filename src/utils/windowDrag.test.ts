import { describe, expect, it } from 'vitest';
import { DRAG_REGION_ATTR, resolveDragRegion, type DragRegionElementLike } from './windowDrag';

interface FakeNode extends DragRegionElementLike {
  tag: string;
  attrs: Record<string, string>;
  parent: FakeNode | null;
  matchesInteractive: boolean;
}

function node(tag: string, attrs: Record<string, string> = {}, interactive = false): FakeNode {
  const el: FakeNode = {
    tag,
    attrs,
    parent: null,
    matchesInteractive: interactive || ['button', 'a', 'input', 'select', 'textarea', 'label'].includes(tag),
    getAttribute(name: string) {
      return Object.prototype.hasOwnProperty.call(el.attrs, name) ? el.attrs[name] : null;
    },
    closest(selector: string) {
      let cur: FakeNode | null = el;
      while (cur) {
        if (selector === `[${DRAG_REGION_ATTR}]` && DRAG_REGION_ATTR in cur.attrs) return cur;
        if (selector.includes('button') && cur.matchesInteractive) return cur;
        cur = cur.parent;
      }
      return null;
    },
  };
  return el;
}

function attach(parent: FakeNode, child: FakeNode): FakeNode {
  child.parent = parent;
  return child;
}

describe('resolveDragRegion', () => {
  it('returns region when clicking the container itself', () => {
    const header = node('header', { [DRAG_REGION_ATTR]: 'true' });
    expect(resolveDragRegion(header)).toBe(header);
  });

  it('resolves bare drag-region attribute and nested text/icon children', () => {
    const header = node('header', { [DRAG_REGION_ATTR]: '' });
    const title = attach(header, node('h1'));
    const svg = attach(title, node('path'));
    expect(resolveDragRegion(title)).toBe(header);
    expect(resolveDragRegion(svg)).toBe(header);
  });

  it('respects data-tauri-drag-region="false" overrides', () => {
    const header = node('header', { [DRAG_REGION_ATTR]: 'true' });
    const blocked = attach(header, node('div', { [DRAG_REGION_ATTR]: 'false' }));
    const inner = attach(blocked, node('span'));
    expect(resolveDragRegion(blocked)).toBeNull();
    expect(resolveDragRegion(inner)).toBeNull();
  });

  it('never drags from buttons or inputs inside a drag region', () => {
    const header = node('header', { [DRAG_REGION_ATTR]: 'true' });
    const btn = attach(header, node('button'));
    const icon = attach(btn, node('svg'));
    const input = attach(header, node('input'));
    expect(resolveDragRegion(btn)).toBeNull();
    expect(resolveDragRegion(icon)).toBeNull();
    expect(resolveDragRegion(input)).toBeNull();
  });

  it('allows explicit opt-in drag button and returns null outside regions', () => {
    const btn = node('button', { [DRAG_REGION_ATTR]: 'true' });
    expect(resolveDragRegion(btn)).toBe(btn);
    expect(resolveDragRegion(node('div'))).toBeNull();
    expect(resolveDragRegion(null)).toBeNull();
  });
});
