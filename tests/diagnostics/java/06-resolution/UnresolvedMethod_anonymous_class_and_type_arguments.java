//! tests: J06005 unresolved-method-in-anonymous-class
//! tests: J06005 unresolved-method-with-type-arguments-in-anonymous-class
//! tests: J06005 unresolved-method-with-type-arguments-on-a-type
//! verdict: javac 27.0.1.1 reject h=f3ca8d7f2723404c compiler.err.cant.resolve.args(-,kindname.method)@11:17 compiler.err.cant.resolve.args.params(-,kindname.method)@17:21 compiler.err.cant.resolve.location.args.params(compiler.misc.location,kindname.method)@21:28
import java.util.List;

class Planner {
    void plan() {
        Object first = new Object() {
            {
                schedule();
//~^ J06005 unresolved-method-in-anonymous-class
            }
        };
        Object second = new Object() {
            {
                this.<Integer>reschedule(1);
//~^ J06005 unresolved-method-with-type-arguments-in-anonymous-class
            }
        };
        Object third = List.<String>assemble();
//~^ J06005 unresolved-method-with-type-arguments-on-a-type
    }
}
