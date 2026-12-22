const FRAME_HEADER_LEN = 3;
const FRAME_STDOUT = 1;
const FRAME_STDERR = 2;
const FRAME_EXIT = 3;

/** Decodes the stream sent to the `ftl.stdio`. */
export class StdioStreamDecoder {
    stdout = "";
    stderr = "";
    readonly exited = Promise.withResolvers<number>();

    private received = Buffer.alloc(0);
    private readonly stdoutDecoder = new TextDecoder();
    private readonly stderrDecoder = new TextDecoder();

    push(data: Buffer) {
        this.received = Buffer.concat([this.received, data]);
        while (this.received.length >= FRAME_HEADER_LEN) {
            const kind = this.received.readUInt8(0);
            const value = this.received.readUInt16LE(1);
            if (kind === FRAME_EXIT) {
                this.exited.resolve(value);
                return;
            }

            const frameLen = FRAME_HEADER_LEN + value;
            if (this.received.length < frameLen) {
                return;
            }

            const payload = this.received.subarray(FRAME_HEADER_LEN, frameLen);
            this.received = this.received.subarray(frameLen);
            switch (kind) {
                case FRAME_STDOUT:
                    this.stdout += this.stdoutDecoder.decode(payload, { stream: true });
                    break;
                case FRAME_STDERR:
                    this.stderr += this.stderrDecoder.decode(payload, { stream: true });
                    break;
                default:
                    this.exited.reject(new Error(`unknown stdio frame: ${kind}`));
                    return;
            }
        }
    }
}
