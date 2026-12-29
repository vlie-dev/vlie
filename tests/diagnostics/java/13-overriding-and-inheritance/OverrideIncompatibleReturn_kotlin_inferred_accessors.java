//! release: 21
//! kotlin-module-name: probe
//! verdict: javac 27.0.1.1 reject h=465b577cd03735c7 compiler.err.method.does.not.override.superclass@27:5 compiler.err.override.incompatible.ret(compiler.misc.cant.override,-)@27:29 compiler.err.method.does.not.override.superclass@34:5 compiler.err.cant.resolve.location.args(compiler.misc.location.1,kindname.method)@50:23 compiler.err.cant.resolve.location.args(compiler.misc.location.1,kindname.method)@52:18
// ===== file: main/p/Models.kt =====
// MODULE: :main ->
package p

open class Base<T>(value: T) {
    @JvmField val field = value
    open var label = "base"
    open var count = 1
    open val size = 1
}
// ===== file: test/q/Use.java =====
// MODULE: :test -> :main
package q;

import java.util.function.Consumer;
import java.util.function.Supplier;
import p.Base;

class Overrides extends Base<String> {
    Overrides() { super(""); }
    @Override public String getLabel() { return ""; }
    @Override public void setLabel(String value) {}
    @Override public void setCount(int value) {}
    @Override public String getSize() { return ""; }
//  ^ J13012 incompatible-result-overrides-nothing
//                          ^ J13004 return-type-against-inferred-getter
}

class Mismatched extends Base<String> {
    Mismatched() { super(""); }
    @Override public void setLabel(Integer value) {}
//  ^ J13012 setter-parameter-against-inferred-property
}

@SuppressWarnings("rawtypes")
class Raw extends Base {
    Raw() { super(""); }
}

class Use extends Base<String> {
    Use() { super(""); }
    void check(Overrides concrete, Raw raw) {
        field.length();
        concrete.field.length();
        Supplier<String> getter = concrete::getLabel;
        Consumer<String> setter = concrete::setLabel;
        concrete.field.missing();
//      ^ J06005 missing-method-on-inherited-generic-field
        raw.field.length();
//      ^ J06005 erased-field-of-raw-superclass
    }
}
