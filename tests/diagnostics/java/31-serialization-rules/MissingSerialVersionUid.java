//! tests: J31001 serializable-class-without-uid
//! xlint: serial
//! verdict: javac 27.0.1.1 accept h=4eda0e5e3dc78f1d compiler.warn.missing.SVUID@6:1 compiler.warn.missing.SVUID@9:10 compiler.warn.missing.SVUID@12:1 compiler.warn.missing.SVUID@16:5
import java.io.Serializable;

class Plain implements Serializable {}
//~^ J31001 serializable-class-without-uid

abstract class Base implements Serializable {}
//~^ J31001 serializable-class-without-uid

class Child extends Plain {}
//~^ J31001 serializable-class-without-uid

class Outer {
    class Inner implements Serializable {}
    //~^ J31001 serializable-class-without-uid
}
