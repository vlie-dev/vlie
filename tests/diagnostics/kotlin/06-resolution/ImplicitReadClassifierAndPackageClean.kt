//! expect: none
//! verdict: kotlinc 2.4.20 accept h=87f9cb22b6d4bc6b
// ===== file: kk/sub/Names.kt =====
package kk.sub
val prop: String = ""
object Obj { val v: String = "" }
class Thing
fun func(): String = ""
// ===== file: Base.java =====
public class Base {
    public int Config() { return 1; }
    public int kk() { return 1; }
}
// ===== file: Use.kt =====
object Config { val size: String = "" }

class C {
    fun Config(): Int = 1
    fun kk(): Int = 1
    fun read(): String = Config.size
    fun readPackage() {
        val p: String = kk.sub.prop
        val v: String = kk.sub.Obj.v
        val t = kk.sub.Thing()
        val f: String = kk.sub.func()
    }
}
class Child : Base() {
    fun read(): String = Config.size
    fun readPackage() {
        val p: String = kk.sub.prop
        val v: String = kk.sub.Obj.v
        val t = kk.sub.Thing()
        val f: String = kk.sub.func()
    }
}
