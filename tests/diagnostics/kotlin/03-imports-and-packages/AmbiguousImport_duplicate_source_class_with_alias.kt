//! verdict: kotlinc 2.4.20 reject h=0d577ebca040e012 CLASSIFIER_REDECLARATION@4:7 CLASSIFIER_REDECLARATION@7:7
// ===== file: x.kt =====
package x.y
class Widget
// ===== file: z.kt =====
package x.y
class Widget
// ===== file: main.kt =====
import x.y.Widget as W
//~^ K03007 duplicate-source-class-with-alias
