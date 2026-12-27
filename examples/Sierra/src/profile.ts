export function elevationPoints(heights: number[]) {
  const step = 300 / Math.max(heights.length - 1, 1);
  return heights
    .map((height, i) => [i * step, 100 - height].join(","))
    .join(" ");
}
