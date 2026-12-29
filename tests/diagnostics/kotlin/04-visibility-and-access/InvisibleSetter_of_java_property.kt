//! tests: K04003 of-java-property
//! verdict: kotlinc 2.4.20 reject h=990d8967c6aac863 INVISIBLE_SETTER@36:7 INVISIBLE_SETTER@38:7 INVISIBLE_SETTER@39:7
// ===== file: p/Beans.java =====
package p;

public class Beans {
    public static class PrivateSetter {
        private String name;
        public String getName() { return name; }
        private void setName(String n) { name = n; }
    }
    public static class ProtectedSetter {
        private String name;
        public String getName() { return name; }
        protected void setName(String n) { name = n; }
    }
    public static class PackageSetter {
        private String name;
        public String getName() { return name; }
        void setName(String n) { name = n; }
    }
}
// ===== file: p/Near.kt =====
package p

fun near(t: Beans.ProtectedSetter, k: Beans.PackageSetter) {
    t.name = "y"
    k.name = "y"
}
// ===== file: q/Use.kt =====
package q

import p.Beans.*

fun assign(r: PrivateSetter, t: ProtectedSetter, k: PackageSetter) {
    r.name = "y"
//    ^^^^ K04003
    t.name = "y" //~ K04003
    k.name = "y" //~ K04003
    println(r.name + t.name + k.name)
}

class Sub : ProtectedSetter() {
    fun f() { name = "y" }
}
