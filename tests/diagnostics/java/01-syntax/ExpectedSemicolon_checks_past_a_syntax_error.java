//! verdict: javac 27.0.1.1 reject h=9bdfba260f507c94 compiler.err.expected@3:22 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@5:19 compiler.err.expected@14:19 compiler.err.generic.array.creation@17:28 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@19:16 compiler.err.invalid.mref(compiler.misc.cant.resolve.location.args,kindname.method)@21:26 compiler.err.missing.meth.body.or.decl.abstract@24:10 compiler.err.annotation.missing.default.value@27:5 compiler.err.annotation.value.must.be.name.value@27:12 compiler.err.switch.expression.no.result.expressions@33:16 compiler.err.unreported.exception.need.to.catch.or.throw@40:9 compiler.err.break.outside.switch.loop@45:20 compiler.err.cont.outside.loop@47:9 compiler.err.no.switch.expression@52:9 compiler.err.unexpected.mref@57:10 compiler.err.initializer.must.be.able.to.complete.normally@61:5 compiler.err.ret.outside.meth@61:7 compiler.err.initializer.must.be.able.to.complete.normally@67:5
// A syntax error leaves the declarations around it to every check.
import java.util.List
//                   ^ J01001
import static java.util.*;
//~^ J03006

@interface Named {
    String value();
    int size() default 0;
}

class Order {
    int broken = 1
//                ^ J01001 checks-past-a-syntax-error

    List<String>[] lists = new List<String>[1];
//                         ^ J09006
    int text = "text";
//             ^ J08001
    Runnable reference = String::missing;
//                       ^ J11012

    void body();
//             ^ J02016

    @Named("a", size = 1)
//  ^ J15003 bare-value-beside-another-element
//         ^ J01101
    void named() {}

    int choose(int k) {
        return switch (k) {
//             ^ J20007
            default -> throw new IllegalStateException();
        };
    }

    void thrown() {
        throw new Exception();
//      ^ J23001
    }

    void jumps(boolean first) {
        if (first) break;
//                 ^ J19001
        continue;
//      ^ J19003
    }

    void yields() {
        yield 1;
//      ^ J19005
    }

    void selects() {
        (String::length).toString();
//      ^ J10006
    }

    { return; }
//  ^ J20002
//    ^ J19006
}

class Endless {
    { while (true); }
//  ^ J20002
}
