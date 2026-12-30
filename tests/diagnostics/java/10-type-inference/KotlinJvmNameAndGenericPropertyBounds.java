//! kotlin-module-name: api
//! verdict: javac 27.0.1.1 reject h=52af93a27893fb87 compiler.err.cant.apply.symbol(compiler.misc.incompatible.bounds,kindname.method)@44:14 compiler.err.cant.apply.symbol(compiler.misc.incompatible.bounds,kindname.method)@49:14 compiler.err.cant.apply.symbol(compiler.misc.incompatible.bounds,kindname.method)@54:13 compiler.err.cant.apply.symbol(compiler.misc.incompatible.bounds,kindname.method)@59:13
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
// ===== file: Api.kt =====
package p

open class Base {
    fun baseMark(): Int = 1
}

class Sub : Base() {
    fun subMark(): Int = 2
}

class Unrelated

@JvmName("renamedId")
fun <T : Base> id(x: T) = x

val <T : Base> T.wrapped: T
    get() = this

class Host {
    @JvmName("pickRenamed")
    fun <T : Base> pick(x: T) = x

    val <T : Base> T.tagValue: T
        get() = this
}
// ===== file: Use.java =====
package p;

public class Use {
    public int valid(Host host, Sub sub) {
        Sub a = ApiKt.renamedId(sub);
        Sub b = ApiKt.getWrapped(sub);
        Sub c = host.pickRenamed(sub);
        Sub d = host.getTagValue(sub);
        return a.subMark() + b.subMark() + c.subMark() + d.subMark();
    }

    public void invalidFacadeMethod(Unrelated u) {
        ApiKt.renamedId(u);
        //~^ J10003 kotlin-jvm-name-and-property-bounds
    }

    public void invalidFacadeProperty(Unrelated u) {
        ApiKt.getWrapped(u);
        //~^ J10003 kotlin-jvm-name-and-property-bounds
    }

    public void invalidClassMethod(Host host, Unrelated u) {
        host.pickRenamed(u);
        //~^ J10003 kotlin-jvm-name-and-property-bounds
    }

    public void invalidClassProperty(Host host, Unrelated u) {
        host.getTagValue(u);
        //~^ J10003 kotlin-jvm-name-and-property-bounds
    }
}
