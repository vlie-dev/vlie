//! tests: J06004 undeclared-name-in-anonymous-class-field-initializer
//! tests: J06004 undeclared-name-in-anonymous-class-initializer-block
//! tests: J06004 undeclared-name-in-class-nested-in-an-anonymous-class-method
//! verdict: javac 27.0.1.1 reject h=692cfc493923306f compiler.err.cant.resolve(-,kindname.variable)@7:22 compiler.err.cant.resolve(-,kindname.variable)@14:28 compiler.err.cant.resolve(-,kindname.variable)@21:32
class Ledger {
    Object entry = new Object() {
        int amount = balance;
//~^ J06004 undeclared-name-in-anonymous-class-field-initializer
    };

    void post() {
        Object line = new Object() {
            {
                int copy = credit;
//~^ J06004 undeclared-name-in-anonymous-class-initializer-block
            }
        };
        Object outer = new Object() {
            void settle() {
                Object inner = new Object() {
                    int rest = debit;
//~^ J06004 undeclared-name-in-class-nested-in-an-anonymous-class-method
                };
            }
        };
    }
}
