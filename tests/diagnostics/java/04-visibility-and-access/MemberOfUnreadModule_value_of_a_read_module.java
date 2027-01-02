//! verdict: javac 27.0.1.1 reject h=aee5898cef753428 compiler.err.package.not.visible(compiler.misc.not.def.access.does.not.read,-)@16:5 compiler.err.not.def.access.class.intf.cant.access.reason(compiler.misc.not.def.access.does.not.read,-)@22:14
// ===== file: hid/module-info.java =====
module hid { exports x; }
// ===== file: hid/x/T.java =====
package x; public class T { public void go() {} }
// ===== file: api/module-info.java =====
module api { requires hid; exports a; }
// ===== file: api/a/Api.java =====
package a; public class Api { public static x.T get() { return null; } }
// ===== file: m/module-info.java =====
module m { requires api; }
// ===== file: m/p/C.java =====
package p;

class C {
    x.T bad;
    //~^ J04003 owner-module-not-required-by-qualified-name

    void use() {
        bad.go();
        var value = a.Api.get();
        value.go();
        //~^ J04011 member-of-a-value-beside-an-erroneous-type
    }
}
