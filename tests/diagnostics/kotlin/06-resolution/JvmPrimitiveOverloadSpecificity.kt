//! verdict: kotlinc 2.5.0 reject h=275be95961da8e88 OVERLOAD_RESOLUTION_AMBIGUITY@25:40
//! tests: K06008 primitive-wrapper-specificity
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
// ===== file: Choice.java =====
public class Choice {
    public static class Primitive {}
    public static class Boxed {}
    public static Primitive choose(double x) { return new Primitive(); }
    public static Boxed choose(Double x) { return new Boxed(); }
    public static Primitive choose(boolean x) { return new Primitive(); }
    public static Boxed choose(Boolean x) { return new Boxed(); }
    public static Primitive choose(long x) { return new Primitive(); }
    public static Boxed choose(Long x) { return new Boxed(); }
    public static Primitive mixed(byte x) { return new Primitive(); }
    public static Boxed mixed(Integer x) { return new Boxed(); }
}
// ===== file: Use.kt =====
fun boxDouble(d: Double?): Choice.Boxed? = Choice.choose(d)
fun primDouble(d: Double): Choice.Primitive? = Choice.choose(d)
fun primBool(b: Boolean): Choice.Primitive? = Choice.choose(b)
fun boxBool(b: Boolean?): Choice.Boxed? = Choice.choose(b)
fun primLong(l: Long): Choice.Primitive? = Choice.choose(l)
fun boxLong(l: Long?): Choice.Boxed? = Choice.choose(l)
fun mixedDifferentPrimitive() = Choice.mixed(1) //~ K06008 primitive-wrapper-specificity
