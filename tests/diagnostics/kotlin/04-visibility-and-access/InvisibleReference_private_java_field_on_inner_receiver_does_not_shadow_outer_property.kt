//! tests: K04002 private-java-field-on-inner-receiver-does-not-shadow-outer-property
//! verdict: kotlinc 2.4.20 reject h=b417790c01db6be7 INVISIBLE_REFERENCE@63:17
// ===== file: p/Context.java =====
package p;

public class Context {
    private boolean clearTarget;
    private boolean keepLines;
    boolean packagePrivateFlag;
    private String onlyPrivate;

    public boolean isClearTarget() { return clearTarget; }
    public void setClearTarget(boolean value) { this.clearTarget = value; }
    public boolean isKeepLines() { return keepLines; }
    public void setKeepLines(boolean value) { this.keepLines = value; }
}
// ===== file: q/Task.kt =====
package q

import p.Context

class Prop<T>(val v: T) {
    fun get(): T = v
}

class OuterBox(val clearTarget: Prop<Boolean>)

// An inaccessible Java field (private or package-private from another package)
// on an inner implicit receiver does not shadow an accessible Kotlin property
// of the same name on an outer receiver.
class Task {
    val clearTarget = Prop(true)
    val keepLines = Prop(true)
    val packagePrivateFlag = Prop(false)

    fun run() {
        Context().apply {
            isClearTarget = clearTarget.get()
            isKeepLines = keepLines.get()
            val flag: Boolean = packagePrivateFlag.get()
        }
    }
}

fun nestedLambda(outer: OuterBox) {
    outer.run {
        Context().apply {
            isClearTarget = clearTarget.get()
        }
    }
}

fun OuterBox.extensionAndApply() {
    Context().apply {
        isClearTarget = clearTarget.get()
    }
}

// Near miss: when no outer accessible property exists, the inaccessible
// private Java field on the inner receiver still reports K04002.
fun nearMiss() {
    Context().apply {
        val s = onlyPrivate
//              ^^^^^^^^^^^ K04002
    }
}
