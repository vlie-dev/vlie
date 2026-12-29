class CastOfPrimitiveClassLiteral {
    Object prim(Object o) { return (Object) int.class; }
    Object voidLit(Object o) { return (Object) void.class; }
    Object arr(Object o) { return (Object) long[].class; }
    Object ref(Object o) { return (Object) String.class; }
}
