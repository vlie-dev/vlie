//! verdict: kotlinc 2.4.20 reject h=0d867f02fcd81457 CANNOT_BE_IMPORTED@8:14
// ===== file: lib.kt =====
package x
class Foo {
    val prop: Int = 1
}
// ===== file: main.kt =====
import x.Foo.prop
//~^ K03003 instance-property
