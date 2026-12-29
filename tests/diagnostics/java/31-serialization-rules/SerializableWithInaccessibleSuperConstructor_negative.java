//! tests: J31013 accessible-super-no-arg-constructor
//! expect: none
//! xlint: serial
//! verdict: javac 27.0.1.1 accept h=c2264f5560873912
import java.io.*;
class Base {
    protected Base() { }
}
class Plain { }
class Sub extends Base implements Serializable {
    private static final long serialVersionUID = 42;
}
class Sub2 extends Plain implements Serializable {
    private static final long serialVersionUID = 42;
}
