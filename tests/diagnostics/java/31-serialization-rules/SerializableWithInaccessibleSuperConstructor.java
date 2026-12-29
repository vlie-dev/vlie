//! xlint: serial
//! verdict: javac 27.0.1.1 accept h=ac0ca4191e7ccbbe compiler.warn.serializable.missing.access.no.arg.ctor@8:1
import java.io.*;
class Base {
    public Base(int foo) { }
    private Base() { }
}
class Sub extends Base implements Serializable {
//~^ J31013 private-super-no-arg-constructor
    private static final long serialVersionUID = 42;
    public Sub() { super(1); }
}
