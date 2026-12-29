//! tests: J32002 division-in-field-initializer
//! xlint: divzero
//! verdict: javac 27.0.1.1 accept h=2994d38bf0327879 compiler.warn.div.zero@6:17 compiler.warn.div.zero@8:24
class FieldMaths {
    int x = 1;
    int y = x / 0;
    //~^ J32002 division-in-field-initializer
    static int z = 2 % (0);
    //~^ J32002 division-in-field-initializer
}
