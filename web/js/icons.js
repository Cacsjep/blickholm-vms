// The icons the kit lacks, until it has them. Drawn like the kit's: filled, 24 by 24, from Material
// Design Icons (Apache 2.0). Built through the DOM, so no text ever becomes markup.

/** Two server units with their lights. The corner at the lower right is left free for a sign. */
const SERVER = 'M3,2H21A1,1 0 0,1 22,3V8A1,1 0 0,1 21,9H3A1,1 0 0,1 2,8V3A1,1 0 0,1 3,2M5,4.5V6.5H7V4.5H5M9,4.5V6.5H13V4.5H9M3,11H11V18H3A1,1 0 0,1 2,17V12A1,1 0 0,1 3,11M5,13.5V15.5H7V13.5H5Z';

const PATHS = {
  // The kinds of node: three servers with a sign each, a building, and layers for the whole.
  recording: `${SERVER}M18,12A5,5 0 0,1 18,22A5,5 0 0,1 18,12Z`,
  failover: `${SERVER}M13,13.5H19V12L23,14.5L19,17V15.5H13V13.5M23,20.5H17V22L13,19.5L17,17V18.5H23V20.5Z`,
  management: `${SERVER}M18,11.5A2,2 0 0,1 18,15.5A2,2 0 0,1 18,11.5M15,18A2,2 0 0,1 15,22A2,2 0 0,1 15,18M21,18A2,2 0 0,1 21,22A2,2 0 0,1 21,18M17.25,14H18.75V16.25H21.75V20H20.25V17.75H15.75V20H14.25V16.25H17.25V14Z`,
  site: 'M5,3V21H11V17.5H13V21H19V3H5M7,5H9V7H7V5M11,5H13V7H11V5M15,5H17V7H15V5M7,9H9V11H7V9M11,9H13V11H11V9M15,9H17V11H15V9M7,13H9V15H7V13M11,13H13V15H11V13M15,13H17V15H15V13M7,17H9V19H7V17M15,17H17V19H15V17Z',
  system: 'M12,16L19.36,10.27L21,9L12,2L3,9L4.63,10.27M12,18.54L4.62,12.81L3,14.07L12,21.07L21,14.07L19.37,12.8L12,18.54Z',
  screen: 'M21,16H3V4H21M21,2H3C1.89,2 1,2.89 1,4V16A2,2 0 0,0 3,18H10V20H8V22H16V20H14V18H21A2,2 0 0,0 23,16V4C23,2.89 22.1,2 21,2Z',
  globe: 'M16.36,14C16.44,13.34 16.5,12.68 16.5,12C16.5,11.32 16.44,10.66 16.36,10H19.74C19.9,10.64 20,11.31 20,12C20,12.69 19.9,13.36 19.74,14M14.59,19.56C15.19,18.45 15.65,17.25 15.97,16H18.92C17.96,17.65 16.43,18.93 14.59,19.56M14.34,14H9.66C9.56,13.34 9.5,12.68 9.5,12C9.5,11.32 9.56,10.65 9.66,10H14.34C14.43,10.65 14.5,11.32 14.5,12C14.5,12.68 14.43,13.34 14.34,14M12,19.96C11.17,18.76 10.5,17.43 10.09,16H13.91C13.5,17.43 12.83,18.76 12,19.96M8,8H5.08C6.03,6.34 7.57,5.06 9.4,4.44C8.8,5.55 8.35,6.75 8,8M5.08,16H8C8.35,17.25 8.8,18.45 9.4,19.56C7.57,18.93 6.03,17.65 5.08,16M4.26,14C4.1,13.36 4,12.69 4,12C4,11.31 4.1,10.64 4.26,10H7.64C7.56,10.66 7.5,11.32 7.5,12C7.5,12.68 7.56,13.34 7.64,14M12,4.03C12.83,5.23 13.5,6.57 13.91,8H10.09C10.5,6.57 11.17,5.23 12,4.03M18.92,8H15.97C15.65,6.75 15.19,5.55 14.59,4.44C16.43,5.07 17.96,6.34 18.92,8M12,2C6.47,2 2,6.5 2,12A10,10 0 0,0 12,22A10,10 0 0,0 22,12A10,10 0 0,0 12,2Z',
};

/** Whether a name is one of the icons above and not one of the kit's. */
export const isOwn = (name) => Object.hasOwn(PATHS, name);

const SVG = 'http://www.w3.org/2000/svg';

/** One of the icons above as an element. */
export function icon(name) {
  const svg = document.createElementNS(SVG, 'svg');
  for (const [key, value] of [['viewBox', '0 0 24 24'], ['width', '20'], ['height', '20'], ['fill', 'currentColor'], ['aria-hidden', 'true']]) {
    svg.setAttribute(key, value);
  }
  const path = document.createElementNS(SVG, 'path');
  path.setAttribute('d', PATHS[name]);
  svg.append(path);
  return svg;
}
