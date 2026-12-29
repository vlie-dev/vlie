//! verdict: javac 27.0.1.1 reject h=d7e5d2be8c790a0f compiler.err.bad.functional.intf.anno.1(compiler.misc.not.a.functional.intf.1,-)@9:1
import java.util.List;

interface I<T> {
    void m(T t);
    void m(List<Integer> t);
}

@FunctionalInterface interface J extends I<List<String>> {}
//~^ J15011
