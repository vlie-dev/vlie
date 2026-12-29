//! xlint: serial
//! verdict: javac 27.0.1.1 accept h=be60bcd0f81b9ffe compiler.warn.externalizable.missing.public.no.arg.ctor@4:1
import java.io.*;
class X implements Externalizable {
//~^ J31014 no-public-no-arg-constructor
    private static final long serialVersionUID = 42;
    public X(int foo) { }
    X() { }
    public void writeExternal(ObjectOutput out) throws IOException { }
    public void readExternal(ObjectInput in) throws IOException, ClassNotFoundException { }
}
