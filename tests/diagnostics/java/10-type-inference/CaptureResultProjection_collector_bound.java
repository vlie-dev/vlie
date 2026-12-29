//! expect: none
//! verdict: javac 27.0.1.1 accept h=56f37a229fbd35a1
import java.util.*;
import java.util.function.*;
import java.util.stream.*;

class A {
    static <R> R with(Supplier<R> s) { return s.get(); }
    List<String> ref(Stream<String> s) { return s.collect(with(Collectors::toList)); }
    List<String> lambda(Stream<String> s) { return s.collect(with(() -> Collectors.toList())); }
}
