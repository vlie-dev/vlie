//! tests: J00014 underscore-at-fraction-or-exponent-edge
//! verdict: javac 27.0.1.1 reject h=dd024d38b4aa77bc compiler.err.illegal.underscore@4:28 compiler.err.illegal.underscore@6:39 compiler.err.illegal.underscore@8:31 compiler.err.illegal.underscore@10:29 compiler.err.illegal.underscore@12:28 compiler.err.illegal.underscore@14:35 compiler.err.illegal.underscore@16:34 compiler.err.illegal.underscore@18:35 compiler.err.illegal.underscore@20:34 compiler.err.illegal.underscore@22:27
class A {
    double fractionEnd = .5_;
                      // ^ J00014 underscore-at-fraction-or-exponent-edge
    double fractionBeforeExponent = .5_e1;
                                 // ^ J00014 underscore-at-fraction-or-exponent-edge
    double exponentStart = .5e_1;
                        // ^ J00014 underscore-at-fraction-or-exponent-edge
    double exponentEnd = 1e1_;
                      // ^ J00014 underscore-at-fraction-or-exponent-edge
    float beforeSuffix = .5_f;
                      // ^ J00014 underscore-at-fraction-or-exponent-edge
    double hexFractionStart = 0x1._8p1;
                           // ^ J00014 underscore-at-fraction-or-exponent-edge
    double hexFractionEnd = 0x1.8_p1;
                         // ^ J00014 underscore-at-fraction-or-exponent-edge
    double hexExponentStart = 0x1p_1;
                           // ^ J00014 underscore-at-fraction-or-exponent-edge
    double hexExponentEnd = 0x1p1_;
                         // ^ J00014 underscore-at-fraction-or-exponent-edge
    double afterSign = 1e+_1;
                    // ^ J00014 underscore-at-fraction-or-exponent-edge
}
