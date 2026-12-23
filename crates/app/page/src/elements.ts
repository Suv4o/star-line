/** Makes an element with these properties and contents. */
export function element<Tag extends keyof HTMLElementTagNameMap>(
  tag: Tag,
  properties: Partial<HTMLElementTagNameMap[Tag]>,
  ...contents: (Node | string)[]
): HTMLElementTagNameMap[Tag] {
  const made = Object.assign(document.createElement(tag), properties);
  made.append(...contents);
  return made;
}

function drawing(viewBox: string, ...paths: Record<string, string>[]): SVGSVGElement {
  const make = (tag: string, attributes: Record<string, string>) => {
    const made = document.createElementNS("http://www.w3.org/2000/svg", tag);
    for (const [name, value] of Object.entries(attributes)) made.setAttribute(name, value);
    return made;
  };
  const made = make("svg", { viewBox, "aria-hidden": "true" }) as SVGSVGElement;
  made.append(...paths.map((path) => make("path", path)));
  return made;
}

/** "folder-open" from Lucide (https://lucide.dev), ISC licence, copyright Lucide Icons and Contributors. */
export const folderIcon = () =>
  drawing("0 0 24 24", {
    d: "m6 14 1.5-2.9A2 2 0 0 1 9.24 10H20a2 2 0 0 1 1.94 2.5l-1.54 6a2 2 0 0 1-1.95 1.5H4a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h3.9a2 2 0 0 1 1.69.9l.81 1.2a2 2 0 0 0 1.67.9H18a2 2 0 0 1 2 2v2",
  });

/** Star trails around a pole at the lower right, to decorate the welcome screen. */
export function starTrails(): SVGSVGElement {
  const colours = ["green-blue", "primary-light", "beige-light", "gray-secondary", "green-blue"];
  const trails = Array.from({ length: 46 }, (_, star) => {
    const distance = 70 + star * 23;
    const start = (star * 137.5 * Math.PI) / 180;
    const end = start + 0.5 + (star % 5) * 0.11;
    const at = (angle: number) =>
      `${(1120 + distance * Math.cos(angle)).toFixed(0)} ${(760 + distance * Math.sin(angle)).toFixed(0)}`;
    return {
      d: `M${at(start)}A${distance} ${distance} 0 0 1 ${at(end)}`,
      stroke: `var(--${colours[star % colours.length]})`,
      "stroke-width": String(1 + (star % 3) * 0.6),
    };
  });
  const made = drawing("0 0 1600 900", ...trails);
  made.setAttribute("preserveAspectRatio", "xMidYMid slice");
  made.classList.add("trails");
  return made;
}
