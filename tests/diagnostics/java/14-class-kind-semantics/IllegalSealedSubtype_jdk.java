//! verdict: javac 27.0.1.1 reject h=ed1c822a605fca6f compiler.err.cant.inherit.from.sealed@2:7
final class Mine implements java.lang.constant.ConstantDesc {
//~^ J14016 jdk-sealed-interface
    public Object resolveConstantDesc(java.lang.invoke.MethodHandles.Lookup l) { return null; }
}
