//! tests: J14004 anonymous-class-method-in-field
//! expect: none
//! verdict: javac 27.0.1.1 accept h=b7a11e0028401d26
@interface Ann {
    Runnable r = new Runnable() { public void run() {} };
}
