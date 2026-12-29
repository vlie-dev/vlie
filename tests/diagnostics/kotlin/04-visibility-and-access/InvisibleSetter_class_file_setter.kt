//! tests: K04003 class-file-setter
//! verdict: kotlinc 2.4.20 reject h=d8a913f431fc114f INVISIBLE_SETTER@28:7 INVISIBLE_SETTER@30:7 INVISIBLE_SETTER@31:7 INVISIBLE_SETTER@37:7 INVISIBLE_SETTER@38:7 INVISIBLE_SETTER@39:9 INVISIBLE_SETTER@40:7 INVISIBLE_SETTER@41:7 INVISIBLE_SETTER@42:9 INVISIBLE_SETTER@46:8 INVISIBLE_SETTER@47:15 INVISIBLE_SETTER@54:9
// ===== file: classpath/beans/p/Bean.java =====
package p;

public class Bean {
    private int count;
    private int size;
    private int kept;
    private int near;
    public int getCount() { return count; }
    public void setCount(int c) { count = c; }
    public int getSize() { return size; }
    private void setSize(int s) { size = s; }
    public int getKept() { return kept; }
    protected void setKept(int k) { kept = k; }
    public int getNear() { return near; }
    void setNear(int n) { near = n; }
}
// ===== file: q/Use.kt =====
package q

import p.Bean

// The class file's access flags hide its setters.
fun assign(b: Bean) {
    b.count = b.size
    b.size = 1
//    ^^^^ K04003
    b.kept = 1 //~ K04003
    b.near = 1 //~ K04003
}

fun update(b: Bean) {
    b.count += 1
    b.count++
    b.size += 1 //~ K04003
    b.size++ //~ K04003
    --b.size //~ K04003
    b.kept -= 1 //~ K04003
    b.kept-- //~ K04003
    ++b.near //~ K04003
}

fun otherReceivers(b: Bean, n: Bean?) {
    n?.size = 1 //~ K04003
    b.apply { size++ } //~ K04003
}

class Sub : Bean() {
    fun f() {
        kept = 1
        kept++
        size = 1 //~ K04003
    }
}
