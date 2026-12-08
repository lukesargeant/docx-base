import { describe, expect, it } from 'vitest';
import { color, fontStack, href, num } from './safe';

describe('safe values', () => {
  it('accepts only hex colours', () => {
    expect(color('FF0000')).toBe('#FF0000');
    expect(color('red')).toBeNull();
    expect(color('FF0000;background:url(x)')).toBeNull();
    expect(color(undefined)).toBeNull();
  });

  it('quotes plain font names and drops the rest', () => {
    expect(fontStack('Georgia')).toMatch(/^"Georgia", .*serif$/);
    expect(fontStack('Courier New')).toContain('monospace');
    expect(fontStack('x"; color: red')).not.toContain('color');
    expect(fontStack(undefined)).toContain('sans-serif');
  });

  it('opens only web and mail links', () => {
    expect(href('https://example.com/a?b=1')).toBe('https://example.com/a?b=1');
    expect(href('mailto:a@example.com')).toBe('mailto:a@example.com');
    expect(href('javascript:alert(1)')).toBeNull();
    expect(href(' JAVASCRIPT:alert(1)')).toBeNull();
    expect(href('data:text/html,x')).toBeNull();
  });

  it('bounds numbers', () => {
    expect(num(5, 0, 10, 1)).toBe(5);
    expect(num(Infinity, 0, 10, 1)).toBe(1);
    expect(num('5', 0, 10, 1)).toBe(1);
  });
});
