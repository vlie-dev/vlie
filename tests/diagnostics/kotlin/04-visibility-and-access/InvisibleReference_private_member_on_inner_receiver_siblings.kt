//! tests: K04002 private-member-on-inner-receiver-siblings
//! verdict: kotlinc 2.4.20 reject h=1c92dc73d924f653 INVISIBLE_REFERENCE@94:25
// ===== file: p/Context.java =====
package p;

public class Context {
    private boolean flag;
    private boolean topFlag;
    private boolean fromJava;

    public boolean isFlag() { return flag; }
    public void setFlag(boolean value) { this.flag = value; }
}
// ===== file: p/Middle.java =====
package p;

public class Middle {
    private int getFlag() { return 1; }
    private int getOnlyHidden() { return 2; }
}
// ===== file: p/OuterJava.java =====
package p;

public class OuterJava {
    public int getFromJava() { return 42; }
}
// ===== file: q/Siblings.kt =====
package q

import p.Context
import p.Middle
import p.OuterJava
import java.util.ArrayList

class Prop<T>(val v: T) {
    fun get(): T = v
}

class KotlinSecret {
    private val flag: Int = 1
}

val topFlag = Prop(true)

// Siblings: Kotlin private val, assignment to an outer var, top-level
// property, outer Java synthetic getter, bytecode package-private field,
// and a three-receiver tower with a middle private Java getter never shadow
// accessible outer properties.
class Task : OuterJava() {
    var flag = Prop(true)
    val elementData = Prop("ok")

    fun kotlinPrivateDoesNotShadow() {
        KotlinSecret().apply {
            val b: Boolean = flag.get()
        }
    }

    fun assignOuterVar() {
        Context().apply {
            flag = Prop(false)
        }
    }

    fun readTopLevel() {
        Context().apply {
            val b: Boolean = topFlag.get()
        }
    }

    fun readOuterJavaGetter() {
        Context().apply {
            val n: Int = fromJava
        }
    }

    fun bytecodePackagePrivateDoesNotShadow() {
        ArrayList<String>().apply {
            val s: String = elementData.get()
        }
    }

    fun threeReceiverHiddenMiddleGetterDoesNotShadow() {
        Middle().apply {
            Context().apply {
                val b: Boolean = flag.get()
            }
        }
    }

    fun threeReceiverHiddenGetterNearMiss() {
        Middle().apply {
            Context().apply {
                val n = onlyHidden
//                      ^^^^^^^^^^ K04002
            }
        }
    }
}
