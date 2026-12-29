//! verdict: javac 27.0.1.1 reject h=ce101452a4ff815b compiler.err.illegal.start.of.expr@5:13 compiler.err.illegal.start.of.expr@7:16 compiler.err.illegal.start.of.expr@9:26 compiler.err.illegal.start.of.expr@11:37 compiler.err.illegal.start.of.expr@13:26 compiler.err.illegal.start.of.expr@15:16 compiler.err.illegal.start.of.expr@17:23 compiler.err.illegal.start.of.expr@19:23 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@21:21 compiler.err.unexpected.type@21:27 compiler.err.dot.class.expected@21:29 compiler.err.illegal.start.of.expr@25:26 compiler.err.illegal.start.of.expr@27:33 compiler.err.illegal.start.of.expr@29:22 compiler.err.illegal.start.of.expr@31:29 compiler.err.illegal.start.of.expr@33:32 compiler.err.illegal.start.of.expr@35:31 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@37:21 compiler.err.illegal.start.of.expr@42:17 compiler.err.illegal.start.of.expr@45:32
// Every construct that takes an expression reports a missing one.
class Order {
    void conditions(int[] prices, boolean open) {
        if () run();
//          ^ J01008 missing-where-one-is-required
        while () run();
//             ^ J01008
        do run(); while ();
//                       ^ J01008
        for (int i = 0; i < 3; i++, ) run();
//                                  ^ J01008
        for (int price : ) run();
//                       ^ J01008
        assert ;
//             ^ J01008
        assert open : ;
//                    ^ J01008
        synchronized () { run(); }
//                    ^ J01008
        int first = prices[];
//                  ^ J06007
//                  ^ J01089
//                  ^ J08006
        int[] all = { 1, , 2 };
//                       ^ J01008
        Runnable action = () -> ;
//                              ^ J01008
        submit(() -> );
//                   ^ J01008
        int chosen = open ? : 2;
//                          ^ J01008
        int other = open ? 1 : ;
//                             ^ J01008
        int converted = (int) ;
//                            ^ J01008
        int after = "text";
//                  ^ J08001
    }

    int select(Object value) {
        switch () { default -> run(); }
//              ^ J01008
        return switch (value) {
            case String s when -> 1;
//                             ^ J01008
            default -> 2;
        };
    }

    void run() {}

    void submit(Runnable action) {}
}
