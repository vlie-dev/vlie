//! tests: J02017 strictfp-on-method
//! verdict: javac 27.0.1.1 accept h=5f65899496776681 compiler.warn.strictfp@4:21 compiler.warn.strictfp@10:33
class Calc {
    strictfp double half(double x) {
    //~^ J02017 strictfp-on-method
        return x / 2;
    }

    interface Shape {
        strictfp default double area() {
        //~^ J02017 strictfp-on-method
            return 0;
        }
    }
}
