//! tests: J06008 var-with-type-arguments
//! verdict: javac 27.0.1.1 reject h=fb0a98df29420e71 compiler.err.illegal.ref.to.restricted.type@6:5 compiler.err.illegal.ref.to.restricted.type@11:5 compiler.err.illegal.ref.to.restricted.type@14:15 compiler.err.illegal.ref.to.restricted.type@18:9
import java.util.List; //~ J50001

class Holders {
    var<String> list() {
//~^ J06008 var-with-type-arguments
        return null;
    }

    var<String> field;
//~^ J06008 var-with-type-arguments

    void take(var<String> p) { }
//~^ J06008 var-with-type-arguments

    void run() {
        var<String> local = null;
//~^ J06008 var-with-type-arguments
    }
}
