//! tests: J54005 off-by-default
//! expect: none
//! verdict: javac 27.0.1.1 accept h=1d8d9702b6adf62a
import java.util.Date;

class DoubleDateComparison {
    boolean notAfter(Date d, Date x) {
        return d.before(x) || d.equals(x);
    }
}
