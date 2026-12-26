//! The names C# and Java have within reach of every file: a type of the
//! projection called one of them would be ambiguous wherever a host names the
//! language's own, so the spec gives it another.

/// The public types without type parameters of the namespaces a new .NET 8
/// project has a `using` of: `System`, `System.Collections.Generic`,
/// `System.IO`, `System.Linq`, `System.Net.Http`, `System.Threading` and
/// `System.Threading.Tasks`.
const DOTNET: &str = "\
    AbandonedMutexException AccessViolationException Action Activator AggregateException \
    ApartmentState AppContext AppDomain AppDomainSetup AppDomainUnloadedException \
    ApplicationException ApplicationId ArgIterator ArgumentException ArgumentNullException \
    ArgumentOutOfRangeException ArithmeticException Array ArrayTypeMismatchException \
    AssemblyLoadEventArgs AssemblyLoadEventHandler AsyncCallback AsyncFlowControl Attribute \
    AttributeTargets AttributeUsageAttribute AutoResetEvent BadImageFormatException Barrier \
    BarrierPostPhaseException Base64FormattingOptions BinaryReader BinaryWriter BitConverter \
    Boolean Buffer BufferedStream Byte ByteArrayContent CLSCompliantAttribute CancellationToken \
    CancellationTokenRegistration CancellationTokenSource CannotUnloadAppDomainException Char \
    CharEnumerator ClientCertificateOption CollectionExtensions CompressedStack \
    ConcurrentExclusiveSchedulerPair ConfigureAwaitOptions Console ConsoleCancelEventArgs \
    ConsoleCancelEventHandler ConsoleColor ConsoleKey ConsoleKeyInfo ConsoleModifiers \
    ConsoleSpecialKey ContextBoundObject ContextCallback ContextMarshalException \
    ContextStaticAttribute Convert CountdownEvent DBNull DataMisalignedException DateOnly \
    DateTime DateTimeKind DateTimeOffset DayOfWeek Decimal Delegate DelegatingHandler Directory \
    DirectoryInfo DirectoryNotFoundException DivideByZeroException DllNotFoundException Double \
    DriveInfo DriveNotFoundException DriveType DuplicateWaitObjectException EndOfStreamException \
    EntryPointNotFoundException Enum Enumerable EnumerableExecutor EnumerableQuery \
    EnumerationOptions Environment EnvironmentVariableTarget ErrorEventArgs ErrorEventHandler \
    EventArgs EventHandler EventResetMode EventWaitHandle Exception ExecutionContext \
    ExecutionEngineException FieldAccessException File FileAccess FileAttributes FileInfo \
    FileLoadException FileMode FileNotFoundException FileOptions FileShare FileStream \
    FileStreamOptions FileStyleUriParser FileSystemAclExtensions FileSystemEventArgs \
    FileSystemEventHandler FileSystemInfo FileSystemWatcher FlagsAttribute FormUrlEncodedContent \
    FormatException FormattableString FtpStyleUriParser GC GCCollectionMode GCGenerationInfo \
    GCKind GCMemoryInfo GCNotificationStatus GenericUriParser GenericUriParserOptions \
    GopherStyleUriParser Guid Half HandleInheritability HashCode HostExecutionContext \
    HostExecutionContextManager HttpClient HttpClientHandler HttpCompletionOption HttpContent \
    HttpIOException HttpKeepAlivePingPolicy HttpMessageHandler HttpMessageInvoker HttpMethod \
    HttpProtocolException HttpRequestError HttpRequestException HttpRequestMessage \
    HttpRequestOptions HttpResponseMessage HttpStyleUriParser HttpVersionPolicy IAsyncDisposable \
    IAsyncResult ICloneable IComparable IConvertible ICustomFormatter IDisposable \
    IFormatProvider IFormattable IOCompletionCallback IOException IOrderedQueryable \
    IQueryProvider IQueryable IServiceProvider ISpanFormattable IThreadPoolWorkItem ITimer \
    IUtf8SpanFormattable ImmutableArrayExtensions Index IndexOutOfRangeException \
    InsufficientExecutionStackException InsufficientMemoryException Int128 Int16 Int32 Int64 \
    IntPtr Interlocked InternalBufferOverflowException InvalidCastException InvalidDataException \
    InvalidOperationException InvalidProgramException InvalidTimeZoneException \
    KeyNotFoundException KeyValuePair LazyInitializer LazyThreadSafetyMode LdapStyleUriParser \
    LoaderOptimization LoaderOptimizationAttribute LocalDataStoreSlot LockCookie \
    LockRecursionException LockRecursionPolicy MTAThreadAttribute ManualResetEvent \
    ManualResetEventSlim MarshalByRefObject MatchCasing MatchType Math MathF \
    MemberAccessException MemoryExtensions MemoryStream MessageProcessingHandler \
    MethodAccessException MidpointRounding MissingFieldException MissingMemberException \
    MissingMethodException ModuleHandle Monitor MulticastDelegate MulticastNotSupportedException \
    MultipartContent MultipartFormDataContent Mutex NativeOverlapped NetPipeStyleUriParser \
    NetTcpStyleUriParser NewsStyleUriParser NonSerializedAttribute NotFiniteNumberException \
    NotImplementedException NotSupportedException NotifyFilters NullReferenceException Nullable \
    Object ObjectDisposedException ObsoleteAttribute OperatingSystem OperationCanceledException \
    OutOfMemoryException OverflowException Overlapped Parallel ParallelEnumerable \
    ParallelExecutionMode ParallelLoopResult ParallelLoopState ParallelMergeOptions \
    ParallelOptions ParallelQuery ParamArrayAttribute ParameterizedThreadStart Path \
    PathTooLongException PeriodicTimer PlatformID PlatformNotSupportedException \
    PreAllocatedOverlapped Queryable Random RandomAccess Range RankException \
    ReadOnlyMemoryContent ReaderWriterLock ReaderWriterLockSlim ReferenceEqualityComparer \
    RegisteredWaitHandle RenamedEventArgs RenamedEventHandler ResolveEventArgs \
    ResolveEventHandler RuntimeArgumentHandle RuntimeFieldHandle RuntimeMethodHandle \
    RuntimeTypeHandle SByte STAThreadAttribute SearchOption SeekOrigin Semaphore \
    SemaphoreFullException SemaphoreSlim SendOrPostCallback SequencePosition \
    SerializableAttribute Single SocketsHttpConnectionContext SocketsHttpHandler \
    SocketsHttpPlaintextStreamFilterContext SpinLock SpinWait StackOverflowException Stream \
    StreamContent StreamReader StreamWriter String StringComparer StringComparison StringContent \
    StringNormalizationExtensions StringReader StringSplitOptions StringWriter \
    SynchronizationContext SynchronizationLockException SystemException Task \
    TaskAsyncEnumerableExtensions TaskCanceledException TaskCompletionSource \
    TaskContinuationOptions TaskCreationOptions TaskExtensions TaskFactory TaskScheduler \
    TaskSchedulerException TaskStatus TaskToAsyncResult TextReader TextWriter Thread \
    ThreadAbortException ThreadExceptionEventArgs ThreadExceptionEventHandler \
    ThreadInterruptedException ThreadPool ThreadPoolBoundHandle ThreadPriority ThreadStart \
    ThreadStartException ThreadState ThreadStateException ThreadStaticAttribute TimeOnly \
    TimeProvider TimeSpan TimeZone TimeZoneInfo TimeZoneNotFoundException Timeout \
    TimeoutException Timer TimerCallback Tuple TupleExtensions Type TypeAccessException TypeCode \
    TypeInitializationException TypeLoadException TypeUnloadedException TypedReference UInt128 \
    UInt16 UInt32 UInt64 UIntPtr UnauthorizedAccessException UnhandledExceptionEventArgs \
    UnhandledExceptionEventHandler UnixFileMode UnmanagedMemoryAccessor UnmanagedMemoryStream \
    UnobservedTaskExceptionEventArgs Uri UriBuilder UriComponents UriCreationOptions UriFormat \
    UriFormatException UriHostNameType UriKind UriParser UriPartial UriTypeConverter ValueTask \
    ValueTuple ValueType Version Void Volatile WaitCallback WaitForChangedResult WaitHandle \
    WaitHandleCannotBeOpenedException WaitHandleExtensions WaitOrTimerCallback \
    WatcherChangeTypes WeakReference";

/// Java 21's public types of `java.lang`.
const JAVA: &str = "\
    AbstractMethodError Appendable ArithmeticException ArrayIndexOutOfBoundsException \
    ArrayStoreException AssertionError AutoCloseable Boolean BootstrapMethodError Byte \
    CharSequence Character Class ClassCastException ClassCircularityError ClassFormatError \
    ClassLoader ClassNotFoundException ClassValue CloneNotSupportedException Cloneable \
    Comparable Deprecated Double Enum EnumConstantNotPresentException Error Exception \
    ExceptionInInitializerError Float FunctionalInterface IllegalAccessError \
    IllegalAccessException IllegalArgumentException IllegalCallerException \
    IllegalMonitorStateException IllegalStateException IllegalThreadStateException \
    IncompatibleClassChangeError IndexOutOfBoundsException InheritableThreadLocal \
    InstantiationError InstantiationException Integer InternalError InterruptedException \
    Iterable LayerInstantiationException LinkageError Long MatchException Math Module \
    ModuleLayer NegativeArraySizeException NoClassDefFoundError NoSuchFieldError \
    NoSuchFieldException NoSuchMethodError NoSuchMethodException NullPointerException Number \
    NumberFormatException Object OutOfMemoryError Override Package Process ProcessBuilder \
    ProcessHandle Readable Record ReflectiveOperationException Runnable Runtime RuntimeException \
    RuntimePermission SafeVarargs ScopedValue SecurityException SecurityManager Short \
    StackOverflowError StackTraceElement StackWalker StrictMath String StringBuffer \
    StringBuilder StringIndexOutOfBoundsException StringTemplate SuppressWarnings System Thread \
    ThreadDeath ThreadGroup ThreadLocal Throwable TypeNotPresentException UnknownError \
    UnsatisfiedLinkError UnsupportedClassVersionError UnsupportedOperationException VerifyError \
    VirtualMachineError Void WrongThreadException";

/// The language that has a type of the name in every file.
pub fn of(name: &str) -> Option<&'static str> {
    let has = |names: &str| names.split_ascii_whitespace().any(|own| own == name);
    if has(DOTNET) {
        Some("C#")
    } else {
        has(JAVA).then_some("Java")
    }
}
