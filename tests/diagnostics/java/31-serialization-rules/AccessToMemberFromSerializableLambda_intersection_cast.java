//! tests: J31015 intersection-cast-target
//! xlint: serial
//! verdict: javac 27.0.1.1 accept h=8f00ca06b0dccf49 compiler.warn.access.to.member.from.serializable.lambda@10:48 compiler.warn.access.to.member.from.serializable.lambda@14:48
import java.io.Serializable;
import java.util.AbstractList;
class Items extends AbstractList<String> {
    public String get(int i) { return ""; }
    public int size() { return 0; }
    Runnable touch() {
        return (Runnable & Serializable) () -> modCount++;
//~^ J31015 intersection-cast-target
    }
    Object trim() {
        return (Serializable & Runnable) () -> removeRange(0, 1);
//~^ J31015 intersection-cast-target
    }
    Object plain() {
        return (Runnable) () -> modCount++;
    }
}
