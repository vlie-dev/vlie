//! xlint: static
//! verdict: javac 27.0.1.1 reject h=a03854dc3c6793c0 compiler.warn.static.not.qualified.by.type(-,kindname.method)@13:10 compiler.err.illegal.static.intf.meth.call@13:12 compiler.warn.static.not.qualified.by.type(-,kindname.method)@15:12
interface StaticIface {
    static void m() {}
}

class StaticCls {
    static void c() {}
}

class UseStaticWithXlint {
    void check(StaticIface s, StaticCls cls) {
        s.m(); //~ J07007
        //~^ J07017
        cls.c(); //~ J07007
    }
}
