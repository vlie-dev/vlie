//! verdict: kotlinc 2.4.20 reject h=d1b16c44515bae3c CANNOT_ALL_UNDER_IMPORT_FROM_SINGLETON@2:26
import kotlin.coroutines.EmptyCoroutineContext.*
//~^ K03004 star-import-from-object-in-jar
