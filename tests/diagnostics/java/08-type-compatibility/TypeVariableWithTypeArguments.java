//! tests: J08031 type-variable-with-arguments
//! verdict: javac 25.0.5 reject h=8ee33a78d5884721 compiler.err.type.found.req(compiler.misc.type.parameter,-)@6:10
import java.util.List;

class Holder<T> {
    List<T<Integer>> items;
//~^ J08031 type-variable-with-arguments
}
