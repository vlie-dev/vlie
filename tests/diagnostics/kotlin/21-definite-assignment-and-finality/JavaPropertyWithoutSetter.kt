//! verdict: kotlinc 2.4.20 reject h=28a9ade77350dc32 VAL_REASSIGNMENT@44:7 VAL_REASSIGNMENT@46:7 VAL_REASSIGNMENT@47:7 VAL_REASSIGNMENT@48:7 VAL_REASSIGNMENT@49:7 VAL_REASSIGNMENT@53:7 VAL_REASSIGNMENT@54:7 VAL_REASSIGNMENT@55:9 VAL_REASSIGNMENT@56:7 VAL_REASSIGNMENT@60:15 VAL_REASSIGNMENT@61:8 VAL_REASSIGNMENT@65:7
// ===== file: p/Beans.java =====
package p;

public class Beans {
    public static class ReadOnly {
        private String name;
        private int count;
        public String getName() { return name; }
        public int getCount() { return count; }
    }
    public static class NoField { public String getName() { return ""; } }
    public static class Mismatched {
        private String name;
        public String getName() { return name; }
        public void setName(Object n) {}
        public void setName(int n) {}
        public void setName(String... n) {}
        public void setName(String n, int i) {}
        public void setName() {}
    }
    public static class StaticSetter {
        private String name;
        public String getName() { return name; }
        public static void setName(String n) {}
    }
    public static class GenericSetter {
        private String name;
        public String getName() { return name; }
        public <T> void setName(String n) {}
    }
    public static class Base { public Object getPart() { return null; } }
    public static class SetterBelow extends Base {
        @Override public String getPart() { return null; }
        public void setPart(Object part) {}
    }
}
// ===== file: q/Use.kt =====
package q

import p.Beans.*

fun assign(r: ReadOnly, f: NoField, m: Mismatched, s: StaticSetter, g: GenericSetter) {
    r.name = "y"
//    ^^^^ K21002 java-property-without-setter
    f.name = "y" //~ K21002 java-property-without-setter
    m.name = "y" //~ K21002 java-property-without-setter
    s.name = "y" //~ K21002 java-property-without-setter
    g.name = "y" //~ K21002 java-property-without-setter
}

fun update(r: ReadOnly, b: SetterBelow) {
    r.count += 1 //~ K21002 java-property-without-setter
    r.count++ //~ K21002 java-property-without-setter
    --r.count //~ K21002 java-property-without-setter
    b.part = "" //~ K21002 java-property-without-setter
}

fun implicit(r: ReadOnly, n: ReadOnly?) {
    r.apply { name = "y" } //~ K21002 java-property-without-setter
    n?.name = "y" //~ K21002 java-property-without-setter
}

fun classFile(f: java.io.File) {
    f.name = "y" //~ K21002 java-property-without-setter
}
