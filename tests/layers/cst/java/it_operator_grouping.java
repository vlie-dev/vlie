//! cst: full
class OperatorGrouping {
    // multiplicative binds tighter than additive.
    Object e1 = 1 + 2 * 3;
    Object e2 = 1 * 2 + 3;

    // binary operators are left associative.
    Object e3 = 1 - 2 - 3;
    Object e4 = a / b * c;
    Object e5 = a == b == c;

    // shift is below additive and above relational.
    Object e6 = a << 1 + 2;
    Object e7 = a < b << c;

    // equality is below relational.
    Object e8 = a == b < c;
    Object e9 = a < b == c;

    // bitwise operators nest and then xor then or.
    Object e10 = a | b ^ c & d;
    Object e11 = a & b == c;

    // logical and binds tighter than logical or.
    Object e12 = a || b && c;
    Object e13 = a && b || c;
    Object e14 = a || b | c;
    Object e15 = a && b | c;
    Object e16 = a | b && c;

    // unary binds tighter than binary.
    Object e17 = -a * b;
    Object e18 = !a && b;

    // postfix binds tighter than prefix.
    Object e19 = -a++;
    Object e20 = a++ * b;

    // ternary is right associative and below logical or.
    Object e21 = a ? b : c ? d : e;
    Object e22 = a || b ? c : d;

    // assignment is right associative and lowest.
    Object e23 = a = b = c;
    Object e24 = a = b ? c : d;
    Object e25 = a += b + c;

    // instanceof is relational.
    Object e26 = a + b instanceof C;
    Object e27 = a instanceof C == b;

}
