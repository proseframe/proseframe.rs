use crate::model::instances::InstanceId;
use crate::store::ObjectId;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Touches {
    pub(crate) text: Vec<ObjectId>,
    pub(crate) formatting: Vec<ObjectId>,
    pub(crate) added: Vec<ObjectId>,
    pub(crate) removed: Vec<ObjectId>,
    pub(crate) moved: Vec<(ObjectId, ObjectId)>,
    pub(crate) order: bool,
    pub(crate) annotations: Vec<InstanceId>,
    pub(crate) objects: Vec<String>,
    pub(crate) blocks: Option<Vec<usize>>,
}

impl Touches {
    pub(crate) fn absorb(&mut self, other: Touches) {
        self.text.extend(other.text);
        self.formatting.extend(other.formatting);
        self.added.extend(other.added);
        self.removed.extend(other.removed);
        self.moved.extend(other.moved);
        self.order |= other.order;
        self.annotations.extend(other.annotations);
        self.objects.extend(other.objects);
    }

    pub(crate) fn is_empty(&self) -> bool {
        *self == Touches::default()
    }
}
