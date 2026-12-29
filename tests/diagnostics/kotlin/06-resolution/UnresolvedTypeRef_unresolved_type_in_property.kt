//! verdict: kotlinc 2.4.20 reject h=c9f4ae3196ecebae UNRESOLVED_REFERENCE@4:14 UNRESOLVED_REFERENCE@4:31
//! tests: K06001 unresolved-type-in-property
//! tests: K06004 unresolved-type-in-property
val service: PaymentGateway = connect() //~ K06004
          // ^^^^^^^^^^^^^^ K06001
val retries: Int = 3
