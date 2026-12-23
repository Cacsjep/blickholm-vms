-- Sound and metadata are streams beside the video. Every stream stored before is video.
alter table bh_stream add column if not exists kind text not null default 'video';
