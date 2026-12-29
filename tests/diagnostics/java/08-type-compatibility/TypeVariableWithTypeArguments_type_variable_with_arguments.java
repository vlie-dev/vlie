//! tests: J08031 type-variable-with-arguments
//! verdict: javac 27.0.1.1 reject h=8ee33a78d5884721 compiler.err.type.found.req(compiler.misc.type.parameter,-)@6:10
import java.util.List;

class Holder<T> {
    List<T<Integer>> items;
//~^ J08031 type-variable-with-arguments
}
