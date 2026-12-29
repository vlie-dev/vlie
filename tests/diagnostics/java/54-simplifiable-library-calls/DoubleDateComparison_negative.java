//! tests: J54005 different-operands
//! tests: J54005 overridden-complement
//! expect: none
//! enable: J54005
//! verdict: javac 27.0.1.1 accept h=57376abcbe920765
import java.util.Date;

class DoubleDateComparison_negative {
    boolean otherArgument(Date d, Date x, Date y) {
        return d.before(x) || d.equals(y);
    }

    boolean otherReceiver(Date d, Date e, Date x) {
        return d.before(x) || e.equals(x);
    }

    boolean conjunction(Date d, Date x) {
        return d.before(x) && d.equals(x);
    }

    boolean opposite(Date d, Date x) {
        return d.before(x) || d.after(x);
    }

    boolean call(Date d, Date x) {
        return !d.after(x);
    }

    boolean overridden(Strict s, Date x) {
        // The subclass defines its own equality.
        return s.before(x) || s.equals(x);
    }

    boolean sideEffect(Date[] dates, Date x, int i) {
        return dates[i++].before(x) || dates[i++].equals(x);
    }

    static class Strict extends Date {
        @Override
        public boolean equals(Object other) {
            return false;
        }

        @Override
        public int hashCode() {
            return 0;
        }
    }

    boolean complementOverridden(LateAfter s, Date x) {
        // The rewrite would call the subclass's own `after`.
        return s.before(x) || s.equals(x);
    }

    boolean otherComplementOverridden(EarlyBefore s, Date x) {
        return s.after(x) || s.equals(x);
    }

    static class LateAfter extends Date {
        @Override
        public boolean after(Date other) {
            return true;
        }
    }

    static class EarlyBefore extends Date {
        @Override
        public boolean before(Date other) {
            return true;
        }
    }
}
