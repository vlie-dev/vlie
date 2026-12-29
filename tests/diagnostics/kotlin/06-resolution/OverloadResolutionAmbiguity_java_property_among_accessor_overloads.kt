//! tests: K06008 java-property-among-accessor-overloads
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=fbfb9e0298e82e2d
// ===== file: p/Beans.java =====
package p;

public class Beans {
    public static class Overloaded {
        private int size;
        public String getSize(int i) { return ""; }
        public String getSize(String... s) { return ""; }
        public int getSize() { return size; }
        public void setSize(String s) {}
        public void setSize(int... s) {}
        public void setSize(int s) { size = s; }
    }
    public static class Base {
        private Object part;
        public Object getPart() { return part; }
        public void setPart(Object p) { part = p; }
    }
    public static class Narrowed extends Base {
        public String getPart(int i) { return ""; }
        @Override public String getPart() { return ""; }
        public void setPart(String p) {}
    }
    public static class Holder<T> {
        private T value;
        public T getValue(int i) { return value; }
        public T getValue() { return value; }
        public void setValue(T v) { value = v; }
    }
    public static class Named extends Holder<String> {
        @Override public String getValue() { return ""; }
    }
}
// ===== file: q/Use.kt =====
package q

import p.Beans.*

fun use(o: Overloaded, n: Narrowed, h: Holder<Int>, m: Named) {
    o.size++
    o.size = o.size + 1
    val size: Int = o.size
    n.part = "p"
    val part: String? = n.part
    h.value = h.value + size
    m.value = part
    val value: String? = m.value
    println(value)
}
