//! expect: none
//! tests: J01001 contextual-keyword-as-name
//! verdict: javac 27.0.1.1 accept h=08e884efa8751f0f
// Each contextual keyword is a name wherever the grammar takes one.
class ContextualKeywords {
    int record, sealed, permits, yield, when, var, module, open, with, to;

    int record(int record) {
        return record;
    }

    int sealed(int sealed) {
        record(sealed);
        this.yield = this.record + sealed;
        permits = when = var;
        record = 1;
        sealed++;
        open = module - with * to;
        return switch (sealed) {
            case 1 -> {
                int when = 2;
                yield when;
            }
            case 2 -> {
                yield (sealed);
            }
            case 3 -> {
                yield -sealed;
            }
            default -> record;
        };
    }
}
