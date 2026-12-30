//! tests: K11003 java-generic-setter-incompatible-listener
//! verdict: kotlinc 2.4.20 reject h=75f5ffac798cd589 ARGUMENT_TYPE_MISMATCH@12:63
// ===== file: j/Label.java =====
package j;
public class Label<T> {
    public interface Listener<T> { void clicked(Label<T> source, T data); }
    public void setListener(Listener<T> listener, T data) {}
}
// ===== file: button.kt =====
import j.Label
class Button : Label<Any>(), Label.Listener<Any?> {
    fun wrong(listener: Label.Listener<String>) { setListener(listener, null) } //~ K11003
    override fun clicked(source: Label<Any?>?, data: Any?) {}
}
