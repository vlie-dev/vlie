//! tests: J08001 wildcard-return-meets-a-wildcard-target
//! expect: none
//! verdict: javac 27.0.1.1 accept h=928e63717d29067b
import java.util.List;
import java.util.Map;
import java.util.function.Supplier;

class T {
    static <X> List<? extends X> ext(X x) { return null; }
    static <X> List<? super X> sup(X x) { return null; }
    static <X> Map<X, ? extends X> map(X x) { return null; }
    static <X> Supplier<? extends X> supplier(X x) { return null; }

    void f() {
        List<? extends Number> a = ext(1);
        List<? super Integer> b = sup(1);
        Map<Number, ? extends Number> c = map(1);
        Supplier<? extends Number> d = supplier(1);
        Number n = d.get();
        Integer i = ext(1).get(0);
    }
}
