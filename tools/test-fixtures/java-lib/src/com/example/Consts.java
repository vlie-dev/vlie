package com.example;

/** Fields whose constant values javac writes as `ConstantValue` attributes. */
public class Consts {
    public static final int I = 7;
    public static final byte B = -3;
    public static final char C = 'x';
    public static final boolean Z = true;
    public static final long L = 1L << 40;
    public static final float F = 0.1f;
    public static final double D = 1e7;
    public static final String S = "a" + 1;

    /** `final`, but its initializer isn't a constant expression. */
    public static final int NOT_CONSTANT = Integer.parseInt("1");

    /** An instance constant variable has the attribute too. */
    public final int instance = 5;

    /** Not `final`, so no constant variable. */
    public static int notFinal = 3;
}
