//! xlint: unchecked
//! verdict: javac 27.0.1.1 accept h=b9bc958cc17655de compiler.warn.prob.found.req(compiler.misc.unchecked.cast.to.type,-)@7:26 compiler.warn.prob.found.req(compiler.misc.unchecked.cast.to.type,-)@12:35 compiler.warn.prob.found.req(compiler.misc.unchecked.cast.to.type,-)@14:20
import java.util.List;

class Casts {
    <T, U> List<U> convert(List<T> list) {
        return (List<U>) list;
        //~^ J09012 parameterized-operand
    }

    <T> T narrow(Object value, List<? extends T> some) {
        List<T> exact = (List<T>) some;
        //~^ J09012 parameterized-operand
        return (T) value;
        //~^ J09012 parameterized-operand
    }
}
