//! tests: J09015 non-reifiable-varargs-without-safe-varargs
//! xlint: unchecked
//! verdict: javac 27.0.1.1 accept h=42869b10aa600a69 compiler.warn.unchecked.varargs.non.reifiable.type@6:32 compiler.warn.unchecked.varargs.non.reifiable.type@8:32 compiler.warn.unchecked.varargs.non.reifiable.type@10:19
import java.util.List;
class Holder<X> {
    static <T> void typed(T... xs) {}
    //~^ J09015 non-reifiable-varargs-without-safe-varargs
    void lists(List<String>... ls) {}
    //~^ J09015 non-reifiable-varargs-without-safe-varargs
    void own(X... os) {}
    //~^ J09015 non-reifiable-varargs-without-safe-varargs
}
