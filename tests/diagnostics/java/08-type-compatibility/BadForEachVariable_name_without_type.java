//! tests: J08029 name-without-type
//! verdict: javac 27.0.1.1 reject h=200d50ed8b25e3ec compiler.err.bad.initializer@7:14
import java.util.List;

class Loops {
    void run(List<String> names) {
        for (name : names) { }
//~^ J08029 name-without-type
    }
}
