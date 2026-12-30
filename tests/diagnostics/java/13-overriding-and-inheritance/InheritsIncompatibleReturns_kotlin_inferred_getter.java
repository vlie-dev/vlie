//! release: 21
//! kotlin-module-name: probe
//! tests: J13022 inferred-getter-result-beside-a-written-one
//! expect: none
//! verdict: javac 27.0.1.1 accept h=537d49ff934219bc
// ===== file: main/p/Measured.kt =====
// MODULE: :main ->
package p

abstract class Measured<T> {
    open val T.length get() = 1
    abstract val String.length: Int
}
// ===== file: test/q/Use.java =====
// MODULE: :test -> :main
package q;

import p.Measured;

abstract class Use extends Measured<String> {}
