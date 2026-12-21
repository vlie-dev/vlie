//! tests: J14003 constructor-in-enum
//! expect: none
//! verdict: javac 25.0.5 accept h=cf95a5847a8996ea
enum Planet {
    EARTH(5.976e+24), MARS(6.421e+23);

    private final double mass;

    Planet(double mass) {
        this.mass = mass;
    }

    double mass() {
        return mass;
    }
}
