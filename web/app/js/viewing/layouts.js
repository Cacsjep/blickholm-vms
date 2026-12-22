// The layouts of the grid: columns, rows and where each cell lies, in reading order. Plain data, no page.

const even = (side) => ({ side, cells: Array.from({ length: side * side }, (_, at) => ({ x: at % side, y: Math.floor(at / side), size: 1 })) });

/** One large cell, and small ones to its right and below it. */
function large(side) {
  const last = side - 1;
  const right = Array.from({ length: last }, (_, y) => ({ x: last, y, size: 1 }));
  const below = Array.from({ length: side }, (_, x) => ({ x, y: last, size: 1 }));
  return { side, cells: [{ x: 0, y: 0, size: last }, ...right, ...below] };
}

export const LAYOUTS = { 1: even(1), '2x2': even(2), '3x3': even(3), '4x4': even(4), '1+5': large(3), '1+7': large(4) };

/** The even layouts a grid grows through when a camera finds no free cell. */
const GROWS = ['1', '2x2', '3x3', '4x4'];

export const sizeOf = (layout) => LAYOUTS[layout].cells.length;

/** The next larger layout, or null when there is none. */
export const larger = (layout) => GROWS.find((name) => sizeOf(name) > sizeOf(layout)) ?? null;
