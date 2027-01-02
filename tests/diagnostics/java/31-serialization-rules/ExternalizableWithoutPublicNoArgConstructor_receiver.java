//! tests: J31014 actual-value-parameter
//! xlint: serial
//! verdict: javac 27.0.1.1 accept h=84696dd40542d87b compiler.warn.externalizable.missing.public.no.arg.ctor@12:12
import java.io.*;
class ReceiverConstructor {
    public class Inner implements Externalizable {
        private static final long serialVersionUID = 1;
        public Inner(ReceiverConstructor ReceiverConstructor.this) {}
        public void readExternal(ObjectInput in) {}
        public void writeExternal(ObjectOutput out) {}
    }
    public class Invalid implements Externalizable {
//~^ J31014 actual-value-parameter
        private static final long serialVersionUID = 1;
        public Invalid(ReceiverConstructor ReceiverConstructor.this, int n) {}
        public void readExternal(ObjectInput in) {}
        public void writeExternal(ObjectOutput out) {}
    }
}
