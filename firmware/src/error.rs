#![allow(dead_code)]

use core::fmt::Debug;

use defmt::{Debug2Format, trace};
use flash_store::FlashStoreError;
use w25q128_driver::FlashError;

/// High-level application error type used across the firmware.
#[derive(Debug)]
pub enum AppError {
    Flash(FlashErrorDetail),
    Other(&'static str),
}

impl AppError {
    /// Creates a flash-related error from a `FlashStoreError`.
    pub fn flash_from_store<SpiError, PinError>(
        operation: FlashOperation,
        error: FlashStoreError<FlashError<SpiError, PinError>>,
    ) -> Self {
        Self::Flash(FlashErrorDetail::from_store_error(operation, error))
    }

    /// Creates a flash-related error from a low-level driver error.
    pub fn flash_from_driver<SpiError, PinError>(
        operation: FlashOperation,
        error: FlashError<SpiError, PinError>,
    ) -> Self {
        Self::Flash(FlashErrorDetail::from_driver_error(operation, error))
    }

    /// Returns the severity associated with this error.
    pub fn severity(&self) -> ErrorSeverity {
        match self {
            AppError::Flash(detail) => detail.severity(),
            AppError::Other(_) => ErrorSeverity::Recoverable,
        }
    }

    fn category(&self) -> &'static str {
        match self {
            AppError::Flash(_) => "flash",
            AppError::Other(_) => "other",
        }
    }
}

/// Severity levels for application errors. Drives how we react to them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorSeverity {
    Recoverable,
    Retryable,
    Fatal,
}

impl ErrorSeverity {
    pub fn as_str(&self) -> &'static str {
        match self {
            ErrorSeverity::Recoverable => "recoverable",
            ErrorSeverity::Retryable => "retryable",
            ErrorSeverity::Fatal => "fatal",
        }
    }
}

/// Abstraction responsible for emitting a human-visible error signal (e.g. LED).
pub trait ErrorSignal {
    fn signal(&mut self, severity: ErrorSeverity, error: &AppError);
}

/// No-op error indicator used until the hardware signal path exists.
#[derive(Debug, Default)]
pub struct NullSignal;

impl ErrorSignal for NullSignal {
    fn signal(&mut self, _severity: ErrorSeverity, _error: &AppError) {}
}

/// Coordinates structured error logging and external signalling.
#[derive(Debug)]
pub struct ErrorReporter<S: ErrorSignal> {
    signal: S,
}

impl<S: ErrorSignal> ErrorReporter<S> {
    pub fn new(signal: S) -> Self {
        Self { signal }
    }

    pub fn signal_mut(&mut self) -> &mut S {
        &mut self.signal
    }

    /// Logs the provided error and triggers the associated signal.
    pub fn report(&mut self, error: AppError) {
        let severity = error.severity();
        match &error {
            AppError::Flash(detail) => {
                let op = detail.operation.as_str();
                let reason = detail.reason.as_str();
                match severity {
                    ErrorSeverity::Fatal => {
                        defmt::error!(
                            "flash error op={=str} reason={=str} severity={=str}",
                            op,
                            reason,
                            severity.as_str()
                        );
                    }
                    ErrorSeverity::Retryable | ErrorSeverity::Recoverable => {
                        defmt::warn!(
                            "flash error op={=str} reason={=str} severity={=str}",
                            op,
                            reason,
                            severity.as_str()
                        );
                    }
                }
            }
            AppError::Other(message) => match severity {
                ErrorSeverity::Fatal => {
                    defmt::error!(
                        "fatal error category={=str} detail={=str}",
                        error.category(),
                        message
                    );
                }
                ErrorSeverity::Retryable | ErrorSeverity::Recoverable => {
                    defmt::warn!(
                        "error category={=str} detail={=str} severity={=str}",
                        error.category(),
                        message,
                        severity.as_str()
                    );
                }
            },
        }

        self.signal.signal(severity, &error);
    }

    /// Reports a flash-store error and emits a verbose trace for debugging.
    pub fn report_flash_store<SpiError, PinError>(
        &mut self,
        operation: FlashOperation,
        error: FlashStoreError<FlashError<SpiError, PinError>>,
    ) where
        SpiError: Debug,
        PinError: Debug,
    {
        trace!(
            "flash-store detail op={=str} err={:?}",
            operation.as_str(),
            Debug2Format(&error)
        );
        self.report(AppError::flash_from_store(operation, error));
    }

    /// Reports a low-level driver error and emits a verbose trace for debugging.
    pub fn report_flash_driver<SpiError, PinError>(
        &mut self,
        operation: FlashOperation,
        error: FlashError<SpiError, PinError>,
    ) where
        SpiError: Debug,
        PinError: Debug,
    {
        trace!(
            "flash-driver detail op={=str} err={:?}",
            operation.as_str(),
            Debug2Format(&error)
        );
        self.report(AppError::flash_from_driver(operation, error));
    }
}

/// Flash operations that can fail.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlashOperation {
    General,
    Identify,
    Init,
    Read,
    Write,
    Erase,
}

impl FlashOperation {
    pub fn as_str(&self) -> &'static str {
        match self {
            FlashOperation::General => "general",
            FlashOperation::Identify => "identify",
            FlashOperation::Init => "init",
            FlashOperation::Read => "read",
            FlashOperation::Write => "write",
            FlashOperation::Erase => "erase",
        }
    }
}

/// Structured metadata for flash errors.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FlashErrorDetail {
    operation: FlashOperation,
    reason: FlashErrorReason,
}

impl FlashErrorDetail {
    fn from_store_error<SpiError, PinError>(
        operation: FlashOperation,
        error: FlashStoreError<FlashError<SpiError, PinError>>,
    ) -> Self {
        let reason = FlashErrorReason::from_store_error(error);
        Self { operation, reason }
    }

    fn from_driver_error<SpiError, PinError>(
        operation: FlashOperation,
        error: FlashError<SpiError, PinError>,
    ) -> Self {
        let reason = FlashErrorReason::from_driver_error(error);
        Self { operation, reason }
    }

    pub fn operation(&self) -> FlashOperation {
        self.operation
    }

    pub fn reason(&self) -> FlashErrorReason {
        self.reason
    }

    pub fn severity(&self) -> ErrorSeverity {
        self.reason.severity()
    }
}

/// High-level categorisation of flash error causes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlashErrorReason {
    Driver(FlashDriverFault),
    OutOfBounds,
    BufferTooSmall,
    InvalidAlignment,
    ChunkSizeZero,
}

impl FlashErrorReason {
    fn from_store_error<SpiError, PinError>(
        error: FlashStoreError<FlashError<SpiError, PinError>>,
    ) -> Self {
        match error {
            FlashStoreError::Flash(inner) => {
                FlashErrorReason::Driver(FlashDriverFault::from_driver_error(inner))
            }
            FlashStoreError::OutOfBounds => FlashErrorReason::OutOfBounds,
            FlashStoreError::BufferTooSmall => FlashErrorReason::BufferTooSmall,
            FlashStoreError::InvalidAlignment => FlashErrorReason::InvalidAlignment,
            FlashStoreError::ChunkSizeZero => FlashErrorReason::ChunkSizeZero,
        }
    }

    fn from_driver_error<SpiError, PinError>(error: FlashError<SpiError, PinError>) -> Self {
        FlashErrorReason::Driver(FlashDriverFault::from_driver_error(error))
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            FlashErrorReason::Driver(fault) => fault.as_str(),
            FlashErrorReason::OutOfBounds => "out_of_bounds",
            FlashErrorReason::BufferTooSmall => "buffer_too_small",
            FlashErrorReason::InvalidAlignment => "invalid_alignment",
            FlashErrorReason::ChunkSizeZero => "chunk_size_zero",
        }
    }

    pub fn severity(&self) -> ErrorSeverity {
        match self {
            FlashErrorReason::Driver(fault) => fault.severity(),
            FlashErrorReason::OutOfBounds
            | FlashErrorReason::BufferTooSmall
            | FlashErrorReason::InvalidAlignment
            | FlashErrorReason::ChunkSizeZero => ErrorSeverity::Recoverable,
        }
    }
}

/// Simplified mapping of low-level flash failures.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlashDriverFault {
    Spi,
    Pin,
    InvalidLength,
    PageBoundaryCrossed,
    AddressOutOfRange,
    BusyTimeout,
}

impl FlashDriverFault {
    fn from_driver_error<SpiError, PinError>(error: FlashError<SpiError, PinError>) -> Self {
        match error {
            FlashError::Spi(_) => FlashDriverFault::Spi,
            FlashError::Pin(_) => FlashDriverFault::Pin,
            FlashError::InvalidLength => FlashDriverFault::InvalidLength,
            FlashError::PageBoundaryCrossed => FlashDriverFault::PageBoundaryCrossed,
            FlashError::AddressOutOfRange => FlashDriverFault::AddressOutOfRange,
            FlashError::BusyTimeout => FlashDriverFault::BusyTimeout,
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            FlashDriverFault::Spi => "spi_fault",
            FlashDriverFault::Pin => "pin_fault",
            FlashDriverFault::InvalidLength => "invalid_length",
            FlashDriverFault::PageBoundaryCrossed => "page_boundary_crossed",
            FlashDriverFault::AddressOutOfRange => "address_out_of_range",
            FlashDriverFault::BusyTimeout => "busy_timeout",
        }
    }

    pub fn severity(&self) -> ErrorSeverity {
        match self {
            FlashDriverFault::BusyTimeout => ErrorSeverity::Retryable,
            FlashDriverFault::InvalidLength
            | FlashDriverFault::PageBoundaryCrossed
            | FlashDriverFault::AddressOutOfRange => ErrorSeverity::Recoverable,
            FlashDriverFault::Spi | FlashDriverFault::Pin => ErrorSeverity::Fatal,
        }
    }
}
