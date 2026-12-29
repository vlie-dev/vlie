//! release: 21
//! kotlin-module-name: probe
//! verdict: javac 27.0.1.1 reject h=49ded1169e8c8e3f compiler.err.cant.resolve.location.args(compiler.misc.location,kindname.method)@47:32 compiler.err.cant.resolve.location.args(compiler.misc.location.1,kindname.method)@49:22 compiler.err.cant.resolve.location.args(compiler.misc.location,kindname.method)@51:40 compiler.err.cant.resolve.location.args(compiler.misc.location,kindname.method)@53:21 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@55:38
// ===== file: main/p/Models.kt =====
// MODULE: :main ->
package p

class Entry(val path: String)

@JvmField val entries = listOf(Entry("a"))

val first = Entry("b")

object Registry {
    const val NAME = "registry"
    var current = Entry("c")
    val computed get() = Entry("d")
}

open class Base {
    @JvmField val items = mutableListOf<Entry>()
    var label = "base"
}
// ===== file: test/q/Use.java =====
// MODULE: :test -> :main
package q;

import java.util.function.Consumer;
import p.Base;
import p.Entry;
import p.ModelsKt;
import p.Registry;

class Use extends Base {
    void check(Base base) {
        ModelsKt.entries.get(0).getPath().length();
        ModelsKt.getFirst().getPath().length();
        Registry.NAME.length();
        Registry.INSTANCE.getCurrent().getPath().length();
        Registry.INSTANCE.getComputed().getPath().length();
        Registry.INSTANCE.setCurrent(new Entry("e"));
        items.get(0).getPath().length();
        base.items.add(new Entry("f"));
        Consumer<String> setter = base::setLabel;
        base.getLabel().length();

        ModelsKt.entries.get(0).missing();
//      ^ J06005 missing-method-on-facade-field
        Registry.NAME.missing();
//      ^ J06005 missing-method-on-constant
        Registry.INSTANCE.getComputed().missing();
//      ^ J06005 missing-method-on-getter-body-property
        items.get(0).missing();
//      ^ J06005 missing-method-on-inherited-field
        Registry.INSTANCE.setCurrent("g");
//                                   ^ J11003 setter-value-of-another-type
    }
}
