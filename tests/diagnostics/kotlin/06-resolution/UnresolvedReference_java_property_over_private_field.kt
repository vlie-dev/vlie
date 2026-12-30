//! tests: K06004 java-property-over-private-field
//! verdict: kotlinc 2.5.0 accept h=98ab7ed39ff3ffa6 ANNOTATIONS_ON_BLOCK_LEVEL_EXPRESSION_ON_THE_SAME_LINE@72:5 WRAPPED_LHS_IN_ASSIGNMENT_WARNING@72:5
// ===== file: p/Beans.java =====
package p;

public class Beans {
    public static class Bean {
        private String name;
        public String getName() { return name; }
        public void setName(String n) { name = n; }
    }
    public static class Derived extends Bean {}
    public static class Fluent {
        private String name;
        public String getName() { return name; }
        public Fluent setName(String n) { name = n; return this; }
    }
    public static class Flag {
        private boolean isOpen;
        public boolean isOpen() { return isOpen; }
        public void setOpen(boolean open) { isOpen = open; }
    }
    public static class Counter {
        private Integer count = 0;
        public int getCount() { return count; }
        public void setCount(Integer c) { count = c; }
    }
    public static class Box<T> {
        private T value;
        public T getValue() { return value; }
        public void setValue(T v) { value = v; }
    }
    public static class Items {
        private java.util.List<String> items;
        public java.util.List<String> getItems() { return items; }
    }
    public static class Base {
        public Object getPart() { return null; }
        public void setPart(Object part) {}
    }
    public static class Narrowed extends Base {
        private String part;
        @Override public String getPart() { return part; }
    }
    // A field the use site sees comes before the accessors.
    public static class Mixed {
        public int open;
        int near;
        protected int kept;
        public String getOpen() { return ""; }
        public String getNear() { return ""; }
        public String getKept() { return ""; }
    }
}
// ===== file: p/Near.kt =====
package p

fun samePackage(m: Beans.Mixed): Int = m.open + m.near + m.kept
// ===== file: q/Use.kt =====
package q

import p.Beans.*

val name = 5

fun direct(r: Bean, d: Derived, f: Fluent, safe: Bean?) {
    r.name = "y"
    val n: String? = r.name
    d.name = n
    f.name = d.name
    safe?.name = "z"
    @Suppress("UNUSED") r.name = "a"
}

fun otherShapes(flag: Flag, c: Counter, b: Box<String>, any: Box<*>, i: Items, w: Narrowed) {
    flag.isOpen = !flag.isOpen
    c.count = 1
    c.count += 2
    c.count++
    --c.count
    b.value = "v"
    val v: String = b.value //~ K46001
    println(any.value)
    i.items += v
    w.part = "p"
    val part: String? = w.part
    println(part)
}

fun implicit(r: Bean) {
    r.apply {
        name = "y"
        this.name = name + "z"
    }
    with(r) { name += "z" }
}

fun <T : Bean> bounded(r: T, a: Any) {
    r.name = "y"
    val n: String? = r.name
    if (a is Bean) a.name = n
}

class Sub : Bean() {
    fun f() {
        name = "y"
        this.name = name + "z"
        super.name = "z"
    }
}

class Outer {
    var name: Int = 1
    fun f(r: Bean) {
        name = 2
        r.apply { name = "s" }
        r.apply { this@Outer.name = 3 }
    }
}

fun packages(m: Mixed) {
    val open: Int = m.open
    val near: String? = m.near
    val kept: String? = m.kept
    println("$open$near$kept")
}

fun classFile(t: Thread) {
    t.name = "worker"
    t.isDaemon = !t.isDaemon
    t.apply { priority += 1 }
}
