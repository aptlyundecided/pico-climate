pub struct TranslatedValueBuffer {
    buffer: [f32; 300],
    count: usize,
}

impl TranslatedValueBuffer {
    /// Creates a new empty buffer with count = 0
    pub fn new() -> Self {
        Self {
            buffer: [0.0; 300],
            count: 0,
        }
    }

    /// Adds a new value to the buffer.
    /// If the buffer is not full, the value is added at the end and count is incremented.
    /// If the buffer is full, all values are shifted left (first entry removed) and
    /// the new value is added at the end.
    pub fn add(&mut self, value: f32) {
        if self.count < 300 {
            self.buffer[self.count] = value;
            self.count += 1;
        } else {
            // Buffer is full, shift all values left
            // Move buffer[1..300] to buffer[0..299]
            self.buffer.copy_within(1..300, 0);
            self.buffer[299] = value;
            // count remains 300
        }
    }

    /// Clears all entries from the buffer and resets the count to 0.
    /// The underlying buffer values remain but are ignored.
    pub fn clear(&mut self) {
        self.count = 0;
    }

    /// Calculates the average of all valid entries currently in the buffer.
    /// Returns 0.0 if the buffer is empty (count == 0) to avoid division by zero.
    pub fn average(&self) -> f32 {
        if self.count == 0 {
            return 0.0;
        }

        let sum: f32 = self.buffer[0..self.count].iter().sum();
        sum / (self.count as f32)
    }

    /// Returns the current number of valid entries in the buffer.
    pub fn count(&self) -> usize {
        self.count
    }
}

impl Default for TranslatedValueBuffer {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_creates_empty_buffer() {
        let buffer = TranslatedValueBuffer::new();
        assert_eq!(buffer.count(), 0);
    }

    #[test]
    fn add_increments_count() {
        let mut buffer = TranslatedValueBuffer::new();
        buffer.add(10.0);
        assert_eq!(buffer.count(), 1);
        buffer.add(20.0);
        assert_eq!(buffer.count(), 2);
    }

    #[test]
    fn add_up_to_capacity() {
        let mut buffer = TranslatedValueBuffer::new();
        for i in 0..300 {
            buffer.add(i as f32);
        }
        assert_eq!(buffer.count(), 300);
    }

    #[test]
    fn shift_when_full() {
        let mut buffer = TranslatedValueBuffer::new();
        // Fill buffer
        for i in 0..300 {
            buffer.add(i as f32);
        }
        assert_eq!(buffer.count(), 300);

        // Add one more - should shift left
        buffer.add(300.0);
        assert_eq!(buffer.count(), 300);

        // First value (0.0) should be gone, last value should be 300.0
        // We can't directly access buffer[0] from outside, but we can check via average
        // The average should reflect the shifted values
        let avg = buffer.average();
        // After shift, buffer contains [1, 2, 3, ..., 299, 300]
        // Sum of 1..300 = 300 * 301 / 2 = 45150
        // Average = 45150 / 300 = 150.5
        assert!((avg - 150.5).abs() < 0.01);
    }

    #[test]
    fn clear_resets_count() {
        let mut buffer = TranslatedValueBuffer::new();
        buffer.add(10.0);
        buffer.add(20.0);
        assert_eq!(buffer.count(), 2);
        buffer.clear();
        assert_eq!(buffer.count(), 0);
    }

    #[test]
    fn average_single_value() {
        let mut buffer = TranslatedValueBuffer::new();
        buffer.add(42.0);
        assert_eq!(buffer.average(), 42.0);
    }

    #[test]
    fn average_multiple_values() {
        let mut buffer = TranslatedValueBuffer::new();
        buffer.add(10.0);
        buffer.add(20.0);
        buffer.add(30.0);
        assert_eq!(buffer.average(), 20.0);
    }

    #[test]
    fn average_empty_buffer() {
        let buffer = TranslatedValueBuffer::new();
        assert_eq!(buffer.average(), 0.0);
    }

    #[test]
    fn average_after_clear() {
        let mut buffer = TranslatedValueBuffer::new();
        buffer.add(10.0);
        buffer.add(20.0);
        buffer.clear();
        assert_eq!(buffer.average(), 0.0);
    }

    #[test]
    fn shift_preserves_order() {
        let mut buffer = TranslatedValueBuffer::new();
        // Fill with sequential values
        for i in 0..300 {
            buffer.add(i as f32);
        }

        // Add one more - first value (0.0) should be removed
        buffer.add(300.0);

        // The buffer should now contain 1..300
        // Average of 1..300 = (1 + 300) * 300 / 2 / 300 = 150.5
        let expected_avg = 150.5;
        let actual_avg = buffer.average();
        assert!(
            (actual_avg - expected_avg).abs() < 0.01,
            "Expected average {}, got {}",
            expected_avg,
            actual_avg
        );
    }

    #[test]
    fn multiple_shifts() {
        let mut buffer = TranslatedValueBuffer::new();
        // Fill buffer
        for i in 0..300 {
            buffer.add(i as f32);
        }

        // Add 100 more values - should shift 100 times
        for i in 0..100 {
            buffer.add((300 + i) as f32);
        }

        assert_eq!(buffer.count(), 300);
        // After 100 shifts, buffer should contain 100..399
        // Average = (100 + 399) * 300 / 2 / 300 = 249.5
        let expected_avg = 249.5;
        let actual_avg = buffer.average();
        assert!(
            (actual_avg - expected_avg).abs() < 0.01,
            "Expected average {}, got {}",
            expected_avg,
            actual_avg
        );
    }
}
