//! tests: J08001 inner-class-clause-argument
//! expect: none
//! verdict: javac 27.0.1.1 accept h=372c9443542e900f
import java.util.ArrayList;
import java.util.List;

// Condition: a supertype clause's argument that names an inner class by its
// simple name takes the enclosing type the clause's class gives it, its own
// enclosing class's or a parameterized superclass's.
class Outer<T> {
    class Inner {}

    class Mid extends ArrayList<Inner> {}
}

class Sub extends Outer<String> {
    class Local extends ArrayList<Inner> {}
}

class Use {
    void m(Outer<String>.Mid mid, Sub.Local local) {
        Outer<String>.Inner a = mid.get(0);
        Outer<String>.Inner b = local.get(0);
        List<Outer<String>.Inner> c = mid;
        List<Outer<String>.Inner> d = local;
    }
}
