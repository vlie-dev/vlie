//! expect: none
//! tests: J08001 overriding-default-reached-on-a-longer-path
//! verdict: javac 27.0.1.1 accept h=c98787ae53d71bf1
// Near miss: under JLS 9.2, an interface inherits only public methods of
// `java.lang.Object` and never protected `Object.clone()`, so calling
// `clone()` on an interface or subinterface declaring covariant `clone()`
// resolves to the interface method with its declared return type and no
// checked `CloneNotSupportedException`.
import java.util.function.Supplier;

interface CloneableNode {
    CloneableNode clone();
}

interface SubNode extends CloneableNode {}

interface BareNode {}

class InterfaceCloneOverrideOk {
    void test(CloneableNode n, SubNode s, BareNode b) {
        CloneableNode a = n.clone();
        CloneableNode c = s.clone();
        Supplier<CloneableNode> fn = n::clone;
        String str = b.toString();
        int h = b.hashCode();
    }
}
