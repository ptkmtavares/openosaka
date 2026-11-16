//! The vectors of a prepared scene: shared while a frame holds them, rebuilt in place once every frame has let go.
//!
//! A [`PreparedScene`] leaves the scene that built it: the mailbox hands it to a presenter, the next frame keeps it as its
//! `previous`, a session keeps one to chain. Its vectors therefore cannot be buffers the next `prepare` simply clears.
//! [`FrameVec`] is such a vector behind an `Arc` (a clone is a reference count, not a copy), and a [`FramePool`] remembers
//! the ones it handed out: `prepare` takes back one that no frame holds any more, with its capacity, instead of allocating.

use std::fmt;
use std::ops::Deref;
use std::sync::Arc;

/// Most vectors a pool keeps track of. A frontend has the frame being prepared, the one in the mailbox with its previous,
/// and the one the presenter holds with its previous: five at most, so eight leave room and still bound what a pool that
/// is held by a long-lived consumer (a test that keeps every frame) can pin. A vector past the bound is an ordinary one:
/// it frees when its last frame goes.
const POOLED: usize = 8;

/// Vectors of a pool that frames hold at once, at most: the frame being prepared, the one in the mailbox with its previous,
/// and the one the presenter holds with its previous. A scene makes its pools with this many vectors ready.
pub(crate) const IN_FLIGHT: usize = 5;

/// An immutable vector shared by the frames that hold it; see the module docs.
pub struct FrameVec<T>(Arc<Vec<T>>);

impl<T> FrameVec<T> {
    /// The vector to write: the elements are copied first when another frame still shares them.
    pub fn make_mut(&mut self) -> &mut Vec<T>
    where
        T: Clone,
    {
        Arc::make_mut(&mut self.0)
    }

    /// Makes this vector hold the elements of `other`, in a buffer of its own: the one it has, with its capacity, when no
    /// other frame shares it (a copy that allocates nothing once the capacity is there), else a new one.
    pub fn copy_from(&mut self, other: &Self)
    where
        T: Clone,
    {
        if Arc::get_mut(&mut self.0).is_none() {
            self.0 = Arc::default();
        }
        Arc::make_mut(&mut self.0).clone_from(&other.0);
    }
}

impl<T> Clone for FrameVec<T> {
    fn clone(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}

impl<T> Default for FrameVec<T> {
    fn default() -> Self {
        Self(Arc::default())
    }
}

impl<T: PartialEq> PartialEq for FrameVec<T> {
    fn eq(&self, other: &Self) -> bool {
        self[..] == other[..]
    }
}

impl<T: fmt::Debug> fmt::Debug for FrameVec<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.iter()).finish()
    }
}

impl<T> From<Vec<T>> for FrameVec<T> {
    fn from(vec: Vec<T>) -> Self {
        Self(Arc::new(vec))
    }
}

impl<T> Deref for FrameVec<T> {
    type Target = [T];

    fn deref(&self) -> &[T] {
        &self.0
    }
}

impl<'a, T> IntoIterator for &'a FrameVec<T> {
    type Item = &'a T;
    type IntoIter = std::slice::Iter<'a, T>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}

/// The vectors a scene handed out, so that it can take one back when the frames that held it are gone.
pub(crate) struct FramePool<T> {
    handed: Vec<Arc<Vec<T>>>,
    /// Capacity of a vector the pool makes: the longest one it has handed out, or the hint it was made with.
    capacity: usize,
}

impl<T> Default for FramePool<T> {
    fn default() -> Self {
        Self { handed: Vec::with_capacity(POOLED), capacity: 0 }
    }
}

impl<T> FramePool<T> {
    /// A pool that already holds `vectors` empty vectors (at most [`POOLED`]) with room for `capacity` elements each, so
    /// that the first frames take theirs without allocating; the vectors it makes later have the room the longest one so
    /// far needed.
    pub(crate) fn with_capacity(vectors: usize, capacity: usize) -> Self {
        let mut pool = Self { handed: Vec::with_capacity(POOLED), capacity };
        pool.handed.extend((0..vectors.min(POOLED)).map(|_| Arc::new(Vec::with_capacity(capacity))));
        pool
    }

    /// An empty vector to fill and [`finish`](Self::finish): one that no frame holds any more (it keeps its capacity), else a
    /// new one. The vector is written through [`FrameVec::make_mut`], which copies nothing while it is not shared.
    pub(crate) fn checkout(&mut self) -> FrameVec<T> {
        let Some(at) = self.handed.iter_mut().position(|vec| Arc::get_mut(vec).is_some()) else {
            return FrameVec(Arc::new(Vec::with_capacity(self.capacity)));
        };
        let mut vec = self.handed.swap_remove(at);
        if let Some(items) = Arc::get_mut(&mut vec) {
            items.clear();
        }
        FrameVec(vec)
    }

    /// Hands out the filled `vec` and remembers it, so that a later [`checkout`](Self::checkout) can take it back.
    pub(crate) fn finish(&mut self, vec: FrameVec<T>) -> FrameVec<T> {
        self.capacity = self.capacity.max(vec.len());
        if self.handed.len() < POOLED {
            self.handed.push(Arc::clone(&vec.0));
        }
        vec
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Fills a checked-out vector with `0..count` and hands it out.
    fn built(pool: &mut FramePool<u32>, count: u32) -> FrameVec<u32> {
        let mut vec = pool.checkout();
        vec.make_mut().extend(0..count);
        pool.finish(vec)
    }

    #[test]
    fn a_vector_no_frame_holds_is_rebuilt_in_place() {
        let mut pool = FramePool::default();
        let first = built(&mut pool, 100);
        let place = first.as_ptr();
        drop(first);
        let mut again = pool.checkout();
        assert!(again.is_empty());
        again.make_mut().extend(0..100);
        assert_eq!(again.as_ptr(), place, "the same allocation is reused, not copied");
    }

    #[test]
    fn a_vector_a_frame_still_holds_is_not_touched() {
        let mut pool = FramePool::default();
        let kept = built(&mut pool, 3);
        let next = built(&mut pool, 5);
        assert_eq!(&*kept, &[0, 1, 2]);
        assert_eq!(&*next, &[0, 1, 2, 3, 4]);
    }

    #[test]
    fn a_clone_shares_until_it_is_written() {
        let mut pool = FramePool::default();
        let original = built(&mut pool, 2);
        let mut copy = original.clone();
        assert_eq!(copy.as_ptr(), original.as_ptr());
        copy.make_mut().push(9);
        assert_eq!(&*original, &[0, 1]);
        assert_eq!(&*copy, &[0, 1, 9]);
    }

    #[test]
    fn a_pool_keeps_track_of_a_bounded_number_of_vectors() {
        let mut pool = FramePool::default();
        let held: Vec<_> = (0..POOLED + 4).map(|_| built(&mut pool, 1)).collect();
        assert_eq!(pool.handed.len(), POOLED);
        drop(held);
        // Every tracked vector is idle now; the untracked ones freed with their frames.
        let taken: Vec<_> = (0..POOLED).map(|_| pool.checkout()).collect();
        assert!(pool.handed.is_empty());
        assert_eq!(taken.len(), POOLED);
    }

    #[test]
    fn a_pool_made_with_capacity_has_its_vectors_ready() {
        let mut pool = FramePool::<u32>::with_capacity(3, 16);
        let ready: Vec<*const u32> = pool.handed.iter().map(|vec| vec.as_ptr()).collect();
        assert_eq!(ready.len(), 3);
        let frames: Vec<_> = (0..3).map(|_| built(&mut pool, 16)).collect();
        assert!(frames.iter().all(|frame| ready.contains(&frame.as_ptr())), "the frames took the vectors made ready");
        // Past the vectors made ready, a new one has the room the pool was made with.
        let extra = pool.checkout();
        assert!(extra.0.capacity() >= 16);
    }
}
