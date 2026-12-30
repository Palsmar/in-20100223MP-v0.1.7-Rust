// One Indev voice packet holds 32 ms of 16 kHz, signed little-endian mono PCM.
// Integrate fractional input samples across render quanta (including 44.1 kHz).
class VoiceCapture extends AudioWorkletProcessor {
    constructor() {
        super();
        this.frame = new DataView(new ArrayBuffer(1024));
        this.index = 0;
        this.width = sampleRate / 16000;
        this.left = this.width;
        this.sum = 0;
        this.active = true;
        this.port.onmessage = () => { this.active = false; };
    }

    process(inputs) {
        if (!this.active) return false;
        const samples = inputs[0][0];
        if (!samples) return true;
        for (let i = 0; i < samples.length; i++) {
            let available = 1;
            while (available > 0) {
                const take = Math.min(available, this.left);
                this.sum += samples[i] * take;
                this.left -= take;
                available -= take;
                if (this.left > 0) continue;
                const value = this.sum * 32768 / this.width;
                this.frame.setInt16(this.index, Math.max(-32768, Math.min(32767, value)), true);
                this.index += 2;
                this.sum = 0;
                this.left = this.width;
                if (this.index === this.frame.byteLength) {
                    this.port.postMessage(this.frame);
                    this.index = 0;
                }
            }
        }
        return true;
    }
}

registerProcessor('indev-voice', VoiceCapture);
