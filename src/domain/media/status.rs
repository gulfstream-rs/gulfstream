string_enum! {
    pub enum Visibility {
        Private => "private",
        Unlisted => "unlisted",
        Public => "public",
    }
}

string_enum! {
    pub enum MediaStatus {
        Importing => "importing",
        Queued => "queued",
        Processing => "processing",
        Ready => "ready",
        Failed => "failed",
        Deleting => "deleting",
    }
}

string_enum! {
    pub enum JobStatus {
        Queued => "queued",
        Running => "running",
        Succeeded => "succeeded",
        Failed => "failed",
        Cancelled => "cancelled",
    }
}

string_enum! {
    pub enum JobKind {
        RemoteImport => "remote_import",
        Transcode => "transcode",
        Delete => "delete",
    }
}
