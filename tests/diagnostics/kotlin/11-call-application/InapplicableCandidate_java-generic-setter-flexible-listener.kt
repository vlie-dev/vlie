//! tests: K11003 java-generic-setter-flexible-listener
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=41b35f921d02c399
// ===== file: j/Label.java =====
package j;
public class Label<T> {
    public interface Listener<T> { void clicked(Label<T> source, T data); }
    public void setListener(Listener<T> listener, T data) {}
}
// ===== file: button.kt =====
import j.Label
class Button : Label<Any>(), Label.Listener<Any?> {
    init { setListener(this, null) }
    override fun clicked(source: Label<Any?>?, data: Any?) {}
}
// ===== after edit: button.kt =====
import j.Label
class Button : Label<Any>(), Label.Listener<Any?> {
    fun wrong(listener: Label.Listener<String>) { setListener(listener, null) }
    override fun clicked(source: Label<Any?>?, data: Any?) {}
}
