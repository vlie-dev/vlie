//! tests: J31015 protected-platform-member
//! tests: J31015 not-serializable-lambda
//! xlint: serial
//! verdict: javac 27.0.1.1 accept h=b722feca48daab45 compiler.warn.access.to.member.from.serializable.lambda@12:22 compiler.warn.access.to.member.from.serializable.lambda@16:22
import java.io.Serializable;
import java.util.AbstractList;
class Items extends AbstractList<String> {
    interface Task extends Runnable, Serializable {}
    public String get(int i) { return ""; }
    public int size() { return 0; }
    Task touch() {
        return () -> modCount++;
//~^ J31015 protected-platform-member
    }
    Task trim() {
        return () -> removeRange(0, 1);
//~^ J31015 protected-platform-member
    }
    Runnable plain() {
        return () -> modCount++;
    }
    Task own() {
        return () -> size();
    }
}
