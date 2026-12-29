//! expect: none
//! tests: J22017 captured-constant-local
//! verdict: javac 27.0.1.1 accept h=1195253b23c79882
// Near miss: under JLS 4.12.4 and 15.29, `static final` primitive and String
// fields declared inside an anonymous or local class are constant variables
// and valid `switch` case labels, including chained constant initializers.
class AnonymousAndLocalStaticFinalOk {
    interface Handler {
        int handle(String key);
    }

    static final Handler HANDLER = new Handler() {
        private static final String PREFIX = "k_";
        private static final String TOTAL = PREFIX + "total";
        private static final String RESULTS = "results";

        @Override
        public int handle(String key) {
            return switch (key) {
                case TOTAL -> 1;
                case RESULTS -> 2;
                default -> 0;
            };
        }
    };

    int localClassSwitch(int code) {
        class Local {
            private static final int ONE = 1;
            private static final int TWO = ONE + 1;

            int decode(int v) {
                return switch (v) {
                    case ONE -> 10;
                    case TWO -> 20;
                    default -> 0;
                };
            }
        }
        return new Local().decode(code);
    }
}
