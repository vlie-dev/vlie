//! verdict: javac 27.0.1.1 reject h=ac95c70b460de3fd compiler.err.instanceof.reifiable.not.safe@7:16
import java.util.ArrayList;
import java.util.List;

class Inspector {
    <T> boolean test(List<T> list) {
        return list instanceof ArrayList<String>;
        //~^ J09020 parameterized-operand
    }

    <T> boolean safe(List<T> list) {
        return list instanceof ArrayList<T>;
    }
}
