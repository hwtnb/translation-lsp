fn main() {
    // Retry only if the remote service
    // reports a temporary failure.
    let retry_count = 3;
    println!("{retry_count}");

    let request = "GET /"; // A request that waits to be sent.
    /* The address that the request is sent to. */ let address = "localhost";
    println!("{request} {address}"); /* Retry only if the remote service
                                        reports a temporary failure. */
}
