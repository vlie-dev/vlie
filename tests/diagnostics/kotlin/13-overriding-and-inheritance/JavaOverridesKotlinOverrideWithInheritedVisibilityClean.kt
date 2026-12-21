//! expect: none
// ===== file: r/Base.java =====
package r;

public abstract class Base {
    protected abstract String getResourcePrefix();
}
// ===== file: k/Printers.kt =====
package k

import r.Base

open class BasePrinter {
    protected open fun ignore(name: String): Boolean = true
}

open class RelevantPrinter : BasePrinter() {
    override fun ignore(name: String): Boolean = name.isEmpty()
}

open class DeepPrinter : RelevantPrinter() {
    override fun ignore(name: String): Boolean = false
}

abstract class Comparison : Base() {
    override fun getResourcePrefix(): String = "x"
}

abstract class KotlinBase {
    protected abstract val resourcePrefix: String
}

abstract class KotlinComparison : KotlinBase() {
    override val resourcePrefix: String
        get() = "y"
}
// ===== file: j/Use.java =====
package j;

import k.Comparison;
import k.DeepPrinter;
import k.KotlinComparison;
import k.RelevantPrinter;

class JavaPrinter extends RelevantPrinter {
    @Override
    protected boolean ignore(String name) {
        return super.ignore(name);
    }
}

class JavaDeepPrinter extends DeepPrinter {
    @Override
    protected boolean ignore(String name) {
        return true;
    }
}

class JavaComparison extends Comparison {
    @Override
    protected String getResourcePrefix() {
        return "z";
    }
}

class JavaKotlinComparison extends KotlinComparison {
    @Override
    protected String getResourcePrefix() {
        return "w";
    }
}
