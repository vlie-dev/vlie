//! enable: J54005
//! verdict: javac 27.0.1.1 accept h=ff5b69aa5cf762e8
import java.util.Date;

class DoubleDateComparison {
    Date d;

    boolean notAfter(Date x) {
        return d.before(x) || d.equals(x); //~ J54005 before-or-equal
    }

    boolean swapped(Date x) {
        return d.equals(x) || d.before(x); //~ J54005 before-or-equal
    }

    boolean notBefore(Date a, Date x) {
        return a.after(x) || a.equals(x); //~ J54005 after-or-equal
    }

    boolean subclass(Sub s, Date x) {
        return s.before(x) || s.equals(x); //~ J54005 before-or-equal
    }

    static class Sub extends Date {}
}
