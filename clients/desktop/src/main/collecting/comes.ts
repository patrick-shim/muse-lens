// The one door for work that begins without the owner. The app asks whatever stands behind it, and
// knows neither who decides the next profile nor how: today the sets of this computer.
export interface Comes {
  /** Something is to come by itself, so a pause holds it back although nothing goes on just now. */
  readonly any: boolean;
  /** Begins what is due. Call often. */
  look(now?: number): Promise<void>;
}
