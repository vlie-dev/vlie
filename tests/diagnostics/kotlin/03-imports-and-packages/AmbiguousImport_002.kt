// ===== file: x.kt =====
package x.y
class Widget
// ===== file: z.kt =====
package x.y
class Widget
// ===== file: main.kt =====
import x.y.Widget as W
//~^ K03007
