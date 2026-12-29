//! tests: J11007 class-file-method
//! verdict: javac 27.0.1.1 reject h=a9d8defc6bbdfaae compiler.err.cant.apply.symbol.noargs(compiler.misc.wrong.number.type.args,kindname.method)@7:15
import java.util.Arrays;

class Calls {
    void run() {
        Arrays.<String, Integer>asList("");
//~^ J11007 class-file-method
    }
}
