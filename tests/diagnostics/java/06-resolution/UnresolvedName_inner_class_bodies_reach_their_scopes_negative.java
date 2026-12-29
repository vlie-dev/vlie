//! tests: J06004 inner-class-bodies-reach-their-scopes
//! expect: none
//! verdict: javac 27.0.1.1 accept h=5b7822a0a0cd8629
class Ledger {
    int opening = 1;

    void post(final int credit) {
        final int debit = 2;
        Object line = new Object() {
            int first = opening + credit;
            int second = first + debit;
            {
                second = first + hashCode();
            }

            void settle() {
                Object inner = new Object() {
                    int rest = first + second + debit + credit + opening;

                    void close() {
                        Object last = new Object() {
                            int sum = rest + first + debit;
                        };
                    }
                };
            }
        };
        class Book {
            int pages = debit;
            int more = pages + opening;
        }
    }
}
