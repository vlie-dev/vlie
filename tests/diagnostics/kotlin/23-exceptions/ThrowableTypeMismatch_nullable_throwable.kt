fun f(e: Throwable?) {
    throw e
       // ^ K23001 nullable-throwable
}
