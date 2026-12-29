//! tests: J31015 class-in-serializable-lambda
//! xlint: serial
//! verdict: javac 27.0.1.1 accept h=3395ae71bf41826b compiler.warn.access.to.member.from.serializable.lambda@11:48
import java.io.Serializable;
import java.util.AbstractList;
class Items extends AbstractList<String> {
    interface Task extends Runnable, Serializable {}
    public String get(int i) { return ""; }
    public int size() { return 0; }
    Task touch() {
        return () -> new Object() { void x() { modCount++; } }.x();
//                                             ^^^^^^^^ J31015 class-in-serializable-lambda
    }
    Runnable plain() {
        return () -> new Object() { void x() { modCount++; } }.x();
    }
}
