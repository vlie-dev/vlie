//! tests: J15030 class-literals
//! expect: none
//! verdict: javac 27.0.1.1 accept h=5b712c711f224222
@interface Kind { Class<?> value(); }
@interface Kinds { Class<?>[] value(); }
class Holder {
    @Kind(int.class) void primitive() {}
    @Kind(int[].class) void array() {}
    @Kind(java.lang.String.class) void qualified() {}
    @Kinds({String.class, Holder.class}) void several() {}
}
