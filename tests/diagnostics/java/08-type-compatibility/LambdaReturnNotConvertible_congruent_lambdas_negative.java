//! tests: J08009 congruent-lambdas
//! expect: none
//! verdict: javac 27.0.1.1 accept h=cb8adda2331c7df5
import java.util.function.Function;
import java.util.function.Supplier;

class L {
    static int one(int a) { return a; }
    static int sum(int... xs) { return 0; }
    int counter;

    void f() {
        Runnable call = () -> System.out.println();
        Runnable assign = () -> counter = 1;
        Runnable empty = () -> { };
        Runnable early = () -> { if (counter > 0) return; counter++; };
        Supplier<Integer> value = () -> 1;
        Supplier<Integer> block = () -> { return 2; };
        Function<Integer, Integer> ref = L::one;
        Function<Integer, Integer> varargs = L::sum;
        Function<String, Integer> unbound = String::length;
        Supplier<String> bound = "x"::trim;
    }
}
