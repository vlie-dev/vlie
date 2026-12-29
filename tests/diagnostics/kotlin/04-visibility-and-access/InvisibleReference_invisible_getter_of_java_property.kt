//! tests: K04002 invisible-getter-of-java-property
//! tests: K04003 invisible-getter-of-java-property
//! verdict: kotlinc 2.4.20 reject h=91ddc823d24dd39f INVISIBLE_REFERENCE@39:7 INVISIBLE_REFERENCE@41:7 INVISIBLE_REFERENCE@42:7 INVISIBLE_REFERENCE@43:7 INVISIBLE_REFERENCE@44:7 INVISIBLE_REFERENCE@49:7 VAL_REASSIGNMENT@49:7 INVISIBLE_SETTER@56:15
// ===== file: p/Beans.java =====
package p;

public class Beans {
    public static class PrivateBoth {
        private String getName() { return ""; }
        private void setName(String n) {}
    }
    public static class PrivateGetter {
        private String getName() { return ""; }
        public void setName(String n) {}
    }
    public static class PrivateGetterAlone { private String getName() { return ""; } }
    public static class ProtectedGetter {
        protected String getName() { return ""; }
        private void setName(String n) {}
    }
    public static class PackageGetter {
        String getName() { return ""; }
        private void setName(String n) {}
    }
    // `url` is the property of both getters, and the public one gives it.
    public static class Two {
        private String getURL() { return ""; }
        public String getUrl() { return ""; }
        public void setUrl(String u) {}
    }
}
// ===== file: q/Use.kt =====
package q

import p.Beans.*

// A hidden getter is reported alone, whether or not its setter is hidden.
fun assign(a: PrivateBoth, b: PrivateGetter, c: ProtectedGetter, d: PackageGetter) {
    a.name = "y"
//    ^^^^ K04002
    a.name += "y" //~ K04002
    b.name = "y" //~ K04002
    c.name = "y" //~ K04002
    d.name = "y" //~ K04002
}

// The property has no setter whether or not its getter is hidden.
fun readOnly(r: PrivateGetterAlone) {
    r.name = "y"
//    ^^^^ K04002
//    ^^^^ K21002 java-property-without-setter
}

// The subclass can access the getter, so the setter is what is hidden.
class Sub : ProtectedGetter() {
    fun f() { name = "y" } //~ K04003
}

fun visible(t: Two) { t.url = t.url + "y" }
