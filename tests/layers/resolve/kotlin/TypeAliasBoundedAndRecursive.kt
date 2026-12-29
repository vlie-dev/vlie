// ===== file: cycle_b/B.kt =====
package cycle_b

import p.ImportCycle

typealias OtherCycle = ImportCycle

// ===== file: p/Bounded.kt =====
package p

import cycle_b.OtherCycle

class Pair<A, B>

typealias Direct = Direct
typealias MutualA = MutualB
typealias MutualB = MutualA
typealias InArg = List<InArg>
typealias ImportCycle = OtherCycle
typealias Malformed = MissingType

class Host {
    typealias Own = Own
    typealias Qualified = Host.Qualified
}

typealias A0 = Int
typealias A1 = Pair<A0, A0>
typealias A2 = Pair<A1, A1>
typealias A3 = Pair<A2, A2>
typealias A4 = Pair<A3, A3>
typealias A5 = Pair<A4, A4>
typealias A6 = Pair<A5, A5>
typealias A7 = Pair<A6, A6>
typealias A8 = Pair<A7, A7>
typealias A9 = Pair<A8, A8>
typealias A10 = Pair<A9, A9>
typealias A11 = Pair<A10, A10>
typealias A12 = Pair<A11, A11>
typealias A13 = Pair<A12, A12>
typealias A14 = Pair<A13, A13>
typealias A15 = Pair<A14, A14>
typealias A16 = Pair<A15, A15>
typealias A17 = Pair<A16, A16>
typealias A18 = Pair<A17, A17>
typealias A19 = Pair<A18, A18>
typealias A20 = Pair<A19, A19>
typealias A21 = Pair<A20, A20>
typealias A22 = Pair<A21, A21>
typealias A23 = Pair<A22, A22>
typealias A24 = Pair<A23, A23>
typealias A25 = Pair<A24, A24>
typealias A26 = Pair<A25, A25>
typealias A27 = Pair<A26, A26>
typealias A28 = Pair<A27, A27>
typealias A29 = Pair<A28, A28>
typealias A30 = Pair<A29, A29>

typealias B1<T, U> = Pair<T, U>
typealias B2<T, U> = B1<B1<T, U>, B1<U, T>>
typealias B3<T, U> = B2<B2<T, U>, B2<U, T>>
typealias B4<T, U> = B3<B3<T, U>, B3<U, T>>
typealias B5<T, U> = B4<B4<T, U>, B4<U, T>>
typealias B6<T, U> = B5<B5<T, U>, B5<U, T>>
typealias B7<T, U> = B6<B6<T, U>, B6<U, T>>
typealias B8<T, U> = B7<B7<T, U>, B7<U, T>>
typealias B9<T, U> = B8<B8<T, U>, B8<U, T>>
typealias B10<T, U> = B9<B9<T, U>, B9<U, T>>
typealias B11<T, U> = B10<B10<T, U>, B10<U, T>>
typealias B12<T, U> = B11<B11<T, U>, B11<U, T>>
typealias B13<T, U> = B12<B12<T, U>, B12<U, T>>
typealias B14<T, U> = B13<B13<T, U>, B13<U, T>>
typealias OversizedAsymmetric = B14<Int, String>
