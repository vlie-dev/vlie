//! tests: J15028 nonconstant-operators-casts-and-div-zero
//! verdict: javac 27.0.1.1 reject h=80147896a6c61997 compiler.err.attribute.value.must.be.constant@36:15 compiler.err.attribute.value.must.be.constant@38:15 compiler.err.attribute.value.must.be.constant@40:15 compiler.err.attribute.value.must.be.constant@42:15 compiler.err.attribute.value.must.be.constant@45:19 compiler.err.attribute.value.must.be.constant@47:19 compiler.err.attribute.value.must.be.constant@49:22 compiler.err.attribute.value.must.be.constant@51:21 compiler.err.attribute.value.must.be.constant@53:18 compiler.err.attribute.value.must.be.constant@55:22 compiler.err.attribute.value.must.be.constant@57:13 compiler.err.attribute.value.must.be.constant@59:14 compiler.err.attribute.value.must.be.constant@61:13 compiler.err.attribute.value.must.be.constant@63:13 compiler.err.attribute.value.must.be.constant@65:13 compiler.err.attribute.value.must.be.constant@67:14 compiler.err.attribute.value.must.be.constant@69:13 compiler.err.attribute.value.must.be.constant@71:18 compiler.err.attribute.value.must.be.constant@73:21
@interface ByteVal {
    byte value();
}

@interface IntVal {
    int value();
}

@interface BoolVal {
    boolean value();
}

@interface DoubleVal {
    double value();
}

@interface StrVal {
    String value();
}

class NonConstantOperatorsCastsAndDivZero {
    static int mutA = 1;
    static int mutB = 2;
    static byte mutByte = 1;
    static boolean mutFlag = true;
    static final int ZERO = 0;
    static Object obj;
    static Number num;
    static Integer boxed;
    static Boolean bobj;
    static StringBuilder sb;
    static CharSequence cs;

    @IntVal(1 / 0) int divZero;
//~^ J15028 nonconstant-operators-casts-and-div-zero
    @IntVal(1 % 0) int modZero;
//~^ J15028 nonconstant-operators-casts-and-div-zero
    @IntVal(1 / (1 - 1)) int divFoldedZero;
//~^ J15028 nonconstant-operators-casts-and-div-zero
    @IntVal(1 / ZERO) int divFinalZero;
//~^ J15028 nonconstant-operators-casts-and-div-zero
    @DoubleVal(1.0 / 0.0) int doubleInfinityOk;
    @BoolVal(mutA == mutB) int eqOp;
//~^ J15028 nonconstant-operators-casts-and-div-zero
    @BoolVal(mutA < mutB) int ltOp;
//~^ J15028 nonconstant-operators-casts-and-div-zero
    @BoolVal(mutFlag && true) int andOp;
//~^ J15028 nonconstant-operators-casts-and-div-zero
    @IntVal(mutFlag ? mutA : mutB) int ternaryOp;
//~^ J15028 nonconstant-operators-casts-and-div-zero
    @IntVal(true ? 1 : mutA) int ternaryShortCircuit;
//~^ J15028 nonconstant-operators-casts-and-div-zero
    @ByteVal(mutFlag ? mutByte : 1) int ternaryNarrowConst;
//~^ J15028 nonconstant-operators-casts-and-div-zero
    @IntVal((int) mutA) int castInt;
//~^ J15028 nonconstant-operators-casts-and-div-zero
    @ByteVal((byte) mutA) int castByte;
//~^ J15028 nonconstant-operators-casts-and-div-zero
    @IntVal((int) obj) int castObjToInt;
//~^ J15028 nonconstant-operators-casts-and-div-zero
    @IntVal((int) num) int castNumToInt;
//~^ J15028 nonconstant-operators-casts-and-div-zero
    @IntVal((int) boxed) int castBoxedToInt;
//~^ J15028 nonconstant-operators-casts-and-div-zero
    @BoolVal((boolean) bobj) int castBobjToBool;
//~^ J15028 nonconstant-operators-casts-and-div-zero
    @StrVal((String) cs) int castCsToStr;
//~^ J15028 nonconstant-operators-casts-and-div-zero
    @BoolVal("a" == obj) int strEqObj;
//~^ J15028 nonconstant-operators-casts-and-div-zero
    @IntVal(mutFlag ? 1 : boxed) int unboxedTernary;
//~^ J15028 nonconstant-operators-casts-and-div-zero
}
