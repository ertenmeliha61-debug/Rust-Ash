//! Two types with a method of the same name.

pub trait Purse {
    fn give(&self) -> u32;
}

#[derive(Clone)]
pub struct Till;
impl Till {
    pub fn take(&self) -> u32 {
        self.close()
    }
    fn close(&self) -> u32 {
        3
    }
}
impl Purse for Till {
    fn give(&self) -> u32 {
        4
    }
}

pub struct Desk {
    pub till: Till,
}
impl Desk {
    pub fn open(&self) -> u32 {
        self.till.take() + self.close()
    }
    pub fn take(&self) -> u32 {
        5
    }
    fn close(&self) -> u32 {
        6
    }
}
