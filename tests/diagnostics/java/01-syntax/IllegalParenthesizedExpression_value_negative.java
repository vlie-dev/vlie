//! tests: J01107 value-in-parentheses
//! expect: none
//! verdict: javac 27.0.1.1 accept h=63fb24c9a07f0024
class Parens {
    static final Integer BOXED = 1;
    Integer field = 2;

    String own = (BOXED).toString();
    String instance = (field).toString();
    int sum = (BOXED) + (field);
    Object cast = (Object) BOXED;
    String literal = ("a").concat("b");
}
