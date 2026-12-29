//! verdict: javac 27.0.1.1 reject h=d602d5980dbb095e compiler.err.generic.array.creation@11:28 compiler.err.illegal.start.of.expr@11:49 compiler.err.illegal.start.of.expr@14:16 compiler.err.illegal.start.of.expr@16:30 compiler.err.illegal.start.of.expr@19:20 compiler.err.illegal.start.of.expr@25:24 compiler.err.unreported.exception.need.to.catch.or.throw@31:9 compiler.err.illegal.start.of.expr@31:15 compiler.err.illegal.start.of.expr@36:20 compiler.err.illegal.start.of.expr@41:20 compiler.err.illegal.start.of.expr@43:13 compiler.err.illegal.start.of.expr@47:19
// A check whose operand the parser found missing reports nothing about it.
import java.util.List;

@interface Named {
    String value();
    int size() default 0;
}

class Order {
    List<String>[] lists = new List<String>[1 + ];
//                         ^ J09006
//                                              ^ J01008
    int text = ;
//             ^ J01008 operand-missing-in-each-check
    Runnable reference = 1 + ;
//                           ^ J01008

    @Named(value = , size = 1)
//                 ^ J01008
    void named() {}

    int choose(int k) {
        return switch (k) {
            default -> ;
//                     ^ J01008
        };
    }

    void thrown() {
        throw ;
//            ^ J01008
    }

    int returned() {
        return 1 + ;
//                 ^ J01008
    }

    void jumps(int n) {
        while (n > ) break;
//                 ^ J01008
        n = ;
//          ^ J01008
    }

    { this.text = ; }
//                ^ J01008
}
