//! verdict: javac 27.0.1.1 reject h=5286fc1d311ff565 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@12:25 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@21:26 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@28:29
// A pattern variable whose type is a member class named by its simple name
// has that class's type where the test holds (JLS 6.5.5.1, 14.30.1), in the
// enclosing class and in a class nested beside it.
class PatternMember {
    static class Custom {
        int processCount;
    }

    void direct(Object o) {
        if (o instanceof Custom custom) {
            Integer i = custom;
            //~^ J08001 pattern-binding-of-member-type
        }
    }

    void negated(Object o) {
        if (!(o instanceof Custom custom)) {
            return;
        }
        String s = custom.processCount;
        //~^ J08001 pattern-binding-of-member-type
    }

    static class Other {
        void nested(Object o) {
            if (o instanceof Custom custom && custom.processCount == 0) {
                Integer i = custom;
                //~^ J08001 pattern-binding-of-member-type
            }
        }
    }
}
