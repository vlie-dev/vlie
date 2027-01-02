//! enable: J54005
//! verdict: javac 27.0.1.1 accept h=8cd2fd9ebf5e1c06
import java.util.Date;

class DoubleDateComparisonFieldIdentity {
    Date value;
    Date limit;
    volatile Date volatileValue;

    boolean mixedReceiver(Date x) {
        return value.before(x) || this.value.equals(x); //~ J54005 before-or-equal
    }

    boolean mixedSwappedAndArgument() {
        return this.value.equals(limit) || value.after(this.limit); //~ J54005 after-or-equal
    }

    boolean otherReceiver(DoubleDateComparisonFieldIdentity other, Date x) {
        return value.before(x) || other.value.equals(x);
    }

    boolean volatileMixed(Date x) {
        return volatileValue.before(x) || this.volatileValue.equals(x);
    }

    boolean volatileArgument() {
        return value.before(volatileValue) || this.value.equals(this.volatileValue);
    }
}
